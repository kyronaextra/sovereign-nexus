"""Round 3: JANA's TLS channel. Certificates are generated at test time with the openssl CLI
(nothing committed). mTLS round trip against a local gRPC server that REQUIRES a client cert."""
import shutil
import subprocess
from concurrent import futures
from decimal import Decimal

import grpc
import pytest

import main
import w4roman_compiler as w4
from w4roman_compiler import pb
import nexus_pb2_grpc as pbg  # noqa: E402

pytestmark = pytest.mark.skipif(shutil.which("openssl") is None, reason="openssl CLI not available")


def _run(*args, cwd):
    subprocess.run(["openssl", *args], cwd=cwd, check=True, capture_output=True)


def _pki(d, name="ca"):
    _run("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "1",
         "-subj", f"/CN={name}", "-keyout", f"{name}.key", "-out", f"{name}.pem", cwd=d)


def _leaf(d, name, ca="ca"):
    (d / f"{name}.ext").write_text("subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth,clientAuth\n")
    _run("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-subj", f"/CN={name}",
         "-keyout", f"{name}.key", "-out", f"{name}.csr", cwd=d)
    _run("x509", "-req", "-in", f"{name}.csr", "-CA", f"{ca}.pem", "-CAkey", f"{ca}.key", "-CAcreateserial",
         "-days", "1", "-extfile", f"{name}.ext", "-out", f"{name}.pem", cwd=d)


class Janus(pbg.JanusServicer):
    def RegisterDecree(self, req, ctx):
        return pb.RegisterDecreeResponse(accepted=True)


@pytest.fixture
def server(tmp_path):
    _pki(tmp_path)
    _leaf(tmp_path, "server")
    _leaf(tmp_path, "client")
    _pki(tmp_path, "other")
    _leaf(tmp_path, "stranger", ca="other")
    rb = lambda n: (tmp_path / n).read_bytes()  # noqa: E731
    creds = grpc.ssl_server_credentials([(rb("server.key"), rb("server.pem"))], root_certificates=rb("ca.pem"),
                                        require_client_auth=True)
    s = grpc.server(futures.ThreadPoolExecutor(max_workers=2))
    pbg.add_JanusServicer_to_server(Janus(), s)
    port = s.add_secure_port("localhost:0", creds)
    s.start()
    yield tmp_path, f"localhost:{port}"
    s.stop(0)


def _register(addr, env):
    c = main.Classification(intent_class="purchase_data", asset="traffic_data", max_price_usdc=Decimal("0.10"), priority="normal")
    d = w4.compile_decree(c,
                          token_address="0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d",
                          payer_address="0x00000000000000000000000000000000000000aa")
    with main.channel(addr, env) as ch:
        return pbg.JanusStub(ch).RegisterDecree(d, timeout=5)


def test_mtls_round_trip_and_refusals(server):
    d, addr = server
    good = {"NEXUS_CA_CERT": str(d / "ca.pem"), "NEXUS_CLIENT_CERT": str(d / "client.pem"),
            "NEXUS_CLIENT_KEY": str(d / "client.key")}
    assert _register(addr, good).accepted
    with pytest.raises(grpc.RpcError):  # no client cert
        _register(addr, {"NEXUS_CA_CERT": str(d / "ca.pem")})
    with pytest.raises(grpc.RpcError):  # client cert from another CA
        _register(addr, {**good, "NEXUS_CLIENT_CERT": str(d / "stranger.pem"), "NEXUS_CLIENT_KEY": str(d / "stranger.key")})
    with pytest.raises(grpc.RpcError):  # client does not trust the server's CA
        _register(addr, {**good, "NEXUS_CA_CERT": str(d / "other.pem")})


def test_channel_config_fails_closed(tmp_path):
    with pytest.raises(ValueError):
        main.channel("janus:57052", {})  # plaintext to a remote host
    main.channel("janus:57052", {"NEXUS_ALLOW_INSECURE": "true"}).close()
    main.channel("127.0.0.1:57052", {}).close()
    main.channel("localhost:57052", {}).close()
    with pytest.raises(ValueError):
        main.channel("127.0.0.1:1", {"NEXUS_CLIENT_CERT": "/x"})  # cert without key
    with pytest.raises(ValueError):
        main.channel("127.0.0.1:1", {"NEXUS_CLIENT_CERT": "/x", "NEXUS_CLIENT_KEY": "/y"})  # cert without CA
    junk = tmp_path / "junk.pem"
    junk.write_text("not a pem")
    with pytest.raises(ValueError):
        main.channel("127.0.0.1:1", {"NEXUS_CA_CERT": str(junk)})
    with pytest.raises(OSError):
        main.channel("127.0.0.1:1", {"NEXUS_CA_CERT": str(tmp_path / "missing.pem")})


class SlowImper(pbg.ImperServicer):
    def SubmitDecree(self, req, ctx):
        import time
        time.sleep(1.0)
        return pb.Receipt(decree_id=req.decree_id, status=pb.SETTLEMENT_STATUS_CONFIRMED, tx_hash="0xabc")


def test_cli_timeout_reports_unknown_never_not_sent(monkeypatch, capsys):
    # Round 3: a client deadline does not stop a payment, so JANA must not claim "not sent".
    monkeypatch.setenv("USDC_CONTRACT_ADDRESS", "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d")
    monkeypatch.setenv("JANA_PAYER_ADDRESS", "0x00000000000000000000000000000000000000aa")
    s = grpc.server(futures.ThreadPoolExecutor(max_workers=2))
    pbg.add_JanusServicer_to_server(Janus(), s)
    pbg.add_ImperServicer_to_server(SlowImper(), s)
    addr = f"127.0.0.1:{s.add_insecure_port('127.0.0.1:0')}"
    s.start()
    try:
        rc = main.main(["buy traffic data under 0.10 USDC", "--imper", addr, "--janus", addr, "--timeout", "0.3"])
    finally:
        s.stop(0)
    out = capsys.readouterr().out
    assert rc == 3 and '"status": "unknown"' in out and "not_sent" not in out
