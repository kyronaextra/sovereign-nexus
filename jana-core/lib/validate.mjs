// Minimal JSON-Schema validator — documented subset only, stdlib-only.
// Supported keywords: type (string or array), properties, required, items,
// minimum (numbers only), enum. Unknown keywords are ignored (documented
// in contracts/README.md). Producers validate before send; a violation is
// a fail-closed 500, never a malformed response.

function typeOk(type, value) {
  switch (type) {
    case "object": return value !== null && typeof value === "object" && !Array.isArray(value);
    case "array": return Array.isArray(value);
    case "string": return typeof value === "string";
    case "integer": return Number.isInteger(value);
    case "number": return typeof value === "number";
    case "boolean": return typeof value === "boolean";
    case "null": return value === null;
    default: return false;
  }
}

function walk(schema, value, path, errors) {
  const types = Array.isArray(schema.type) ? schema.type : (schema.type ? [schema.type] : []);
  if (types.length > 0 && !types.some(t => typeOk(t, value))) {
    errors.push(`${path}: expected type ${types.join("|")}`);
    return;
  }
  if (value !== null && typeof value === "object" && !Array.isArray(value)) {
    for (const req of schema.required ?? []) {
      if (!(req in value)) errors.push(`${path}: missing required field ${req}`);
    }
    for (const [key, sub] of Object.entries(schema.properties ?? {})) {
      if (key in value) walk(sub, value[key], path ? `${path}.${key}` : key, errors);
    }
  }
  if (Array.isArray(value) && schema.items) {
    value.forEach((item, i) => walk(schema.items, item, `${path}[${i}]`, errors));
  }
  if (typeof value === "number" && schema.minimum !== undefined && value < schema.minimum) {
    errors.push(`${path}: ${value} below minimum ${schema.minimum}`);
  }
  if (schema.enum !== undefined && !schema.enum.includes(value)) {
    errors.push(`${path}: not in enum ${JSON.stringify(schema.enum)}`);
  }
}

export function validate(schema, value) {
  const errors = [];
  walk(schema, value, "", errors);
  return errors;
}
