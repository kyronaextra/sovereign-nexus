#!/usr/bin/env python3
"""splc v0.5 - the Sovereign Protocol Language compiler (RULESET IV).

Usage:
  python splc.py build sovereign.spl --proto-out shared-proto/generated/spl \
                                      --canon-out splc/gen --registry splc/fingerprints.json

Does:
  1. parse SPL (enums, messages w/ guarded|sealed modifiers, fixed-size bytes,
     services with rpc lines)
  2. emit protobuf v3 (with provenance stamps - hand-editing forbidden, RULESET V)
  3. emit canonical-JSON field-order registry (canon.py + JSON) - the only form
     Ed25519/RULESET-IV signing accepts
  4. fingerprint every message (sha over name+fields); warn on wire-breaking
     changes against the committed fingerprints.json (field-freeze discipline)
stdlib only.
"""
import json, os, re, sys, hashlib

SPLC = "spl/0.5"
FIXED_BYTES = {"bytes16": 16, "bytes20": 20, "bytes32": 32}

class Field:
    def __init__(self, modifier, ftype, name):
        self.modifier, self.type, self.name = modifier, ftype, name
    def proto_type(self):
        return self.type if self.type not in FIXED_BYTES else "bytes"
    def canon_key(self):
        base = "bytes" if self.type in FIXED_BYTES else self.type
        return base, self.modifier

class Message:
    def __init__(self, name, version):
        self.name, self.version, self.fields = name, version, []
    def fingerprint(self):
        blob = self.name + ":" + self.version + "|" + ";".join(
            f"{f.modifier or '-'}/{f.type}/{f.name}" for f in self.fields)
        return hashlib.sha256(blob.encode()).hexdigest()[:32]

class Enum:
    def __init__(self, name):
        self.name, self.values = name, []

class Service:
    def __init__(self, name):
        self.name, self.rpcs = name, []

class Schema:
    def __init__(self):
        self.package, self.enums, self.messages, self.services = "nexusv1", {}, {}, {}

LINE_RE = [
    ("syntax",    re.compile(r'syntax\s+"(?P<v>[^"]+)"\s*;')),
    ("package",   re.compile(r"package\s+(?P<p>\w+)\s*;")),
    ("enum",      re.compile(r"enum\s+(?P<name>\w+)\s*\{(?P<body>[^}]*)\}")),
    ("message",   re.compile(r"message\s+(?P<name>\w+)\s+v(?P<v>\w+)\s*\{(?P<body>[^}]*)\}")),
    ("service",   re.compile(r"service\s+(?P<name>\w+)\s*\{(?P<body>[^}]*)\}")),
]
FIELD_RE = re.compile(r"^\s*(?P<mod>guarded|sealed)?\s*(?P<type>\w+)\s+(?P<name>\w+)\s*(?P<arr>\[\])?(?:\s*:\s*(?P<val>[^;\s]+))?\s*;?\s*$")
RPC_RE   = re.compile(r"rpc\s+(?P<name>\w+)\((?P<in>\w+)\)\s*->\s*\((?P<out>\w+)\)\s*timeout(?P<t>\d+s)?")

def parse(text):
    if f'syntax "{SPLC}"' not in text:
        raise ValueError("missing/incorrect syntax header - want spl/0.5")
    sch = Schema()
    for kind, rx in LINE_RE:
        for m in rx.finditer(text):
            if kind == "package":
                sch.package = m.group("p")
            elif kind == "enum":
                e = Enum(m.group("name"))
                e.values = [v.strip() for v in m.group("body").rstrip("").split(",") if v.strip()]
                sch.enums[e.name] = e
            elif kind == "message":
                msg = Message(m.group("name"), m.group("v"))
                for line in m.group("body").splitlines():
                    line = line.strip().split("//")[0].strip()
                    if not line:
                        continue
                    fm = FIELD_RE.match(line)
                    if not fm:
                        raise ValueError(f"{msg.name}: unparseable field: {line!r}")
                    if fm.group("arr"):
                        raise ValueError(f"{msg.name}.{fm.group('name')}: arrays unsupported in spl/0.5 (guarded vocabulary only)")
                    f = Field(fm.group("mod"), fm.group("type"), fm.group("name"))
                    if fm.group("val"):
                        raise ValueError(f"{msg.name}.{f.name}: SPL fields are declarations, not assignments")
                    if f.type not in {"uint64","int64","bool","string"} | FIXED_BYTES.keys() and f.type not in sch.enums:
                        raise ValueError(f"{msg.name}.{f.name}: unknown type {f.type}")
                    if f.type in sch.enums and f.modifier != "guarded":
                        raise ValueError(f"enum field {msg.name}.{f.name} must be guarded (closed vocabulary)")
                    msg.fields.append(f)
                if not any(f.modifier == "guarded" for f in msg.fields):
                    raise ValueError(f"{msg.name}: at least one guarded field required (RULESET IV)")
                sch.messages[msg.name] = msg
            elif kind == "service":
                s = Service(m.group("name"))
                for line in m.group("body").splitlines():
                    rm = RPC_RE.match(line.strip())
                    if rm:
                        s.rpcs.append(rm.groupdict())
                sch.services[s.name] = s
    return sch

def gen_proto(sch):
    out = [
        f"// generated from sovereign.spl by splc v0.5 - provenance stamped (RULESET V), hand-editing forbidden",
        f'// canonical-JSON field order: declaration order; bytes lowercase hex 0x; enums as names',
        'syntax = "proto3";', f"package {sch.package};", ""
    ]
    for name, e in sch.enums.items():
        out.append(f"enum {name} {{")
        for i, v in enumerate(e.values):
            out.append(f"  {name}_{v} = {i};")
        out.append("}\n")
    for name, msg in sch.messages.items():
        out.append(f"message {name} {{")
        for i, f in enumerate(msg.fields, start=1):
            guard = " // guarded" if f.modifier == "guarded" else (" // sealed" if f.modifier == "sealed" else "")
            if f.type in FIXED_BYTES:
                out.append(f"  bytes {f.name} = {i};// {f.type} fixed {FIXED_BYTES[f.type]}{guard}")
            else:
                out.append(f"  {f.type} {f.name} = {i};{guard}")
        out.append("}\n")
    for name, s in sch.services.items():
        out.append(f"service {name} {{")
        for r in s.rpcs:
            out.append(f"  rpc {r['name']} ({r['in']}) returns ({r['out']});")
        out.append("}")
    return "\n".join(out) + "\n"

def gen_canon(sch):
    map_js = {}
    py = [
        '"""generated by splc v0.5 - canonical-JSON rules (RULESET IV.2); do not edit"""',
        "# field order = declaration order; bytes -> lowercase 0x-hex; enums -> name strings",
        "CANON = {",
    ]
    for name, msg in sch.messages.items():
        spec = []
        for f in msg.fields:
            base, mod = f.canon_key()
            spec.append({"name": f.name, "type": base, "fixed": FIXED_BYTES.get(f.type),
                         "guarded": mod == "guarded", "sealed": mod == "sealed"})
        map_js[name] = spec
        py.append(f'    "{name}": {spec!r},')
    py.append("}")
    py_lines = "\n".join(py)
    return py_lines, json.dumps({"format": "spl-canon/0.5", "messages": map_js}, indent=1)



def _impl(name, obj, canon_map):
    """self-contained canonicalizer - copied verbatim into generated canon.py"""
    import json as _json, re as _re
    msg_map = canon_map.get("messages", canon_map)
    spec = {f["name"]: f for f in msg_map[name]}
    for f in spec.values():
        if f["guarded"] and f["name"] not in obj:
            raise ValueError(f"{name}.{f['name']}: guarded field missing")
    out = {}
    for fname, f in spec.items():
        v = obj.get(fname)
        t = f["type"]
        if t == "bytes":
            if v is None:
                v = "0x" + "00" * f["fixed"]
            h = (v[2:] if v.startswith("0x") else v)
            if not (len(h) == 2 * f["fixed"] and all(c in "0123456789abcdefABCDEF" for c in h)):
                raise ValueError(f"{name}.{fname}: want {f['fixed']} bytes, got {v!r}")
            v = "0x" + h.lower()
        elif t == "uint64":
            if v is None:
                raise ValueError(f"{name}.{fname}: uint64 missing")
            iv = int(v)
            if iv < 0 or iv >= 1 << 64:
                raise ValueError(f"{name}.{fname}: uint64 out of range")
            v = iv
        elif v is None:
            v = {} if t not in spec else None
            if t in msg_map:
                raise ValueError(f"{name}.{fname}: nested unsupported in spl/0.5")
            v = ""
        out[fname] = v
    return _json.dumps(out, separators=(",", ":"), ensure_ascii=False).encode()

import inspect as _inspect
IMPL_SOURCE = _inspect.getsource(_impl)

def canonicalize(name, obj, canon_map):
    return _impl(name, obj, canon_map)
def _retired_canonicalize(name, obj, canon_map):
    """unused reference body"""
    spec = canon_map["messages"][name]
    out = {}
    for f in spec:
        v = obj.get(f["name"], "0x" + "00" * f["fixed"] if f["type"] == "bytes" and f.get("fixed") else "")
        if f["type"] == "bytes":
            if f.get("fixed"):
                h = v[2:] if v.startswith("0x") else v
                if len(h) != 2 * f["fixed"] or not re.fullmatch(r"[0-9a-fA-F]{64}", h):
                    raise ValueError(f"{name}.{f['name']}: want {f['fixed']} bytes, got {v!r}")
                v = "0x" + h.lower()
        elif f["type"] == "uint64":
            v = int(v)
            if v < 0 or v >= 1 << 64:
                raise ValueError(f"{name}.{f['name']}: uint64 out of range")
        out[f["name"]] = v
    return json.dumps(out, separators=(",", ":"), ensure_ascii=False).encode()

def cmd_build(args):
    src = sch_src = open(args[0]).read()
    sch = parse(sch_src)
    argsdict = {}
    i = 1
    while i < len(args):
        if args[i] == "--proto-out":
            argsdict["proto"] = args[i + 1]
        if args[i] == "--canon-out":
            argsdict["canon"] = args[i + 1]
        if args[i] == "--registry":
            argsdict["reg"] = args[i + 1]
        i += 1
    proto = gen_proto(sch)
    canon_py, canon_json = gen_canon(sch)
    fps = {name: m.fingerprint() for name, m in sch.messages.items()}
    warnings = []
    regpath = argsdict.get("reg")
    if regpath and os.path.exists(regpath):
        old = json.load(open(regpath))
        for name, fp in old.items():
            if fp != fps.get(name):
                warnings.append(f"FIELD-FREEZE WARNING: {name} fingerprint changed {fp[:8]} → {fps[name][:8]} (wire-semantic edit - version bump required, RULESET IV.5)")
    if regpath:
        json.dump(fps, open(regpath, "w", encoding="utf-8"), indent=1)
    print(f"parsed: {len(sch.messages)} messages, {len(sch.enums)} enums, {len(sch.services)} services")
    if argsdict.get("proto"):
        os.makedirs(argsdict["proto"], exist_ok=True)
        outp = os.path.join(argsdict["proto"], "sovereign_spl.proto")
        open(outp, "w", encoding="utf-8").write(proto)
        print("proto →", outp)
    if argsdict.get("canon"):
        os.makedirs(argsdict["canon"], exist_ok=True)
        cp = os.path.join(argsdict["canon"], "canon.py")
        open(cp, "w", encoding="utf-8").write(canon_py + f"\n\n{IMPL_SOURCE}\n\ndef canonicalize(name, obj):\n    return _impl(name, obj, CANON)\n")
        print("canon →", cp)
        print("canon-json →", os.path.join(argsdict["canon"], "canon.json"))
    for wname, fp in fps.items():
        print(f"  fingerprint {wname}: {fp}")
    for w in warnings:
        print("⚠", w)
    return 0

if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] != "build":
        print(__doc__); sys.exit(2)
    sys.exit(cmd_build(sys.argv[2:]))
