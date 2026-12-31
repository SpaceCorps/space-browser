//! Bounded JSON Schema subset for WebMCP. Unsupported assertions fail closed.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
pub const MAX_VALUE_BYTES: usize = 32 * 1024;
const MAX_DEPTH: usize = 12;
const MAX_NODES: usize = 1024;
const MAX_MEMBERS: usize = 128;
const MAX_STRING: usize = 8192;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchemaError {
    pub path: String,
    pub reason: &'static str,
}
impl SchemaError {
    fn at(path: &str, reason: &'static str) -> Self {
        Self {
            path: path.to_owned(),
            reason,
        }
    }
}
type Result<T> = std::result::Result<T, SchemaError>;
/// Validate shape/size before recursive serializers or schema compilers run.
pub fn bounded_value(root: &Value) -> Result<()> {
    let mut stack = vec![(root, 0usize)];
    let mut nodes = 0;
    let mut bytes = 0;
    while let Some((v, d)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_NODES || d > MAX_DEPTH {
            return Err(SchemaError::at("$", "value structural budget exceeded"));
        }
        match v {
            Value::String(s) => {
                if s.len() > MAX_STRING {
                    return Err(SchemaError::at("$", "string budget exceeded"));
                }
                bytes += s.len()
            }
            Value::Object(o) => {
                if o.len() > MAX_MEMBERS {
                    return Err(SchemaError::at("$", "object member budget exceeded"));
                }
                for (k, v) in o {
                    if k.len() > 128 {
                        return Err(SchemaError::at("$", "key length exceeded"));
                    }
                    bytes += k.len();
                    stack.push((v, d + 1));
                }
            }
            Value::Array(a) => {
                if a.len() > MAX_MEMBERS {
                    return Err(SchemaError::at("$", "array member budget exceeded"));
                }
                stack.extend(a.iter().map(|v| (v, d + 1)));
            }
            Value::Number(n) => {
                // JavaScript/WebMCP numbers use IEEE-754. Reject integers beyond
                // the exactly interoperable safe range rather than rounding a
                // permission-relevant numeric constraint at the schema boundary.
                const SAFE: u64 = 9_007_199_254_740_991;
                if n.as_u64().is_some_and(|x| x > SAFE)
                    || n.as_i64().is_some_and(|x| x.unsigned_abs() > SAFE)
                    || n.as_f64().is_some_and(|x| {
                        !x.is_finite() || (x.fract() == 0. && x.abs() > SAFE as f64)
                    })
                {
                    return Err(SchemaError::at(
                        "$",
                        "number outside interoperable safe range",
                    ));
                }
                bytes += 24;
            }
            _ => bytes += 24,
        }
        if bytes > MAX_VALUE_BYTES {
            return Err(SchemaError::at("$", "value byte budget exceeded"));
        }
    }
    if serde_json::to_vec(root)
        .map_err(|_| SchemaError::at("$", "JSON serialization failed"))?
        .len()
        > MAX_VALUE_BYTES
    {
        return Err(SchemaError::at("$", "serialized byte budget exceeded"));
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Object,
    Array,
    String,
    Integer,
    Number,
    Boolean,
    Null,
}
#[derive(Clone, Debug)]
pub struct Schema {
    raw: Value,
    root: Node,
}
#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    properties: BTreeMap<String, Node>,
    required: BTreeSet<String>,
    additional: bool,
    items: Option<Box<Node>>,
    min_len: Option<usize>,
    max_len: Option<usize>,
    min: Option<f64>,
    max: Option<f64>,
    allowed: Option<Vec<Value>>,
}
fn child(path: &str, k: &str) -> String {
    format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"))
}
impl Schema {
    pub fn compile(raw: Value) -> Result<Self> {
        bounded_value(&raw)?;
        let root = Node::parse(&raw, "$")?;
        Ok(Self { raw, root })
    }
    pub fn raw(&self) -> &Value {
        &self.raw
    }
    pub fn validate(&self, v: &Value) -> Result<()> {
        bounded_value(v)?;
        self.root.validate(v, "$")
    }
}
fn bound(v: Option<&Value>, path: &str) -> Result<Option<usize>> {
    v.map(|x| {
        x.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= MAX_STRING)
            .ok_or_else(|| SchemaError::at(path, "invalid nonnegative bound"))
    })
    .transpose()
}
fn number(v: Option<&Value>, path: &str) -> Result<Option<f64>> {
    v.map(|x| {
        x.as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| SchemaError::at(path, "invalid numeric bound"))
    })
    .transpose()
}
impl Node {
    fn parse(v: &Value, path: &str) -> Result<Self> {
        let o = v.as_object().ok_or_else(|| {
            SchemaError::at(
                path,
                "schema must be an object with supported explicit type",
            )
        })?;
        let kind = match o.get("type").and_then(Value::as_str) {
            Some("object") => Kind::Object,
            Some("array") => Kind::Array,
            Some("string") => Kind::String,
            Some("integer") => Kind::Integer,
            Some("number") => Kind::Number,
            Some("boolean") => Kind::Boolean,
            Some("null") => Kind::Null,
            _ => return Err(SchemaError::at(path, "unsupported or absent type")),
        };
        let common = [
            "type",
            "title",
            "description",
            "enum",
            "default",
            "examples",
            "$schema",
        ];
        let specific: &[&str] = match kind {
            Kind::Object => &[
                "properties",
                "required",
                "additionalProperties",
                "minProperties",
                "maxProperties",
            ],
            Kind::Array => &["items", "minItems", "maxItems"],
            Kind::String => &["minLength", "maxLength"],
            Kind::Integer | Kind::Number => &["minimum", "maximum"],
            _ => &[],
        };
        for k in o.keys() {
            if !common.contains(&k.as_str()) && !specific.contains(&k.as_str()) {
                return Err(SchemaError::at(
                    &child(path, k),
                    "unsupported schema keyword",
                ));
            }
        }
        if let Some(s) = o.get("$schema")
            && !matches!(
                s.as_str(),
                Some(
                    "https://json-schema.org/draft/2020-12/schema"
                        | "https://json-schema.org/draft/2019-09/schema"
                        | "http://json-schema.org/draft-07/schema#"
                )
            )
        {
            return Err(SchemaError::at(path, "unsupported schema dialect"));
        }
        let mut properties = BTreeMap::new();
        let mut required = BTreeSet::new();
        if let Some(p) = o.get("properties") {
            let p = p
                .as_object()
                .ok_or_else(|| SchemaError::at(path, "properties must be object"))?;
            for (k, x) in p {
                properties.insert(k.clone(), Self::parse(x, &child(path, k))?);
            }
        }
        if let Some(r) = o.get("required") {
            let r = r
                .as_array()
                .ok_or_else(|| SchemaError::at(path, "required must be array"))?;
            for k in r {
                let s = k
                    .as_str()
                    .ok_or_else(|| SchemaError::at(path, "required entries must be strings"))?;
                if !required.insert(s.to_owned()) {
                    return Err(SchemaError::at(path, "duplicate required member"));
                }
            }
        }
        let additional = match o.get("additionalProperties") {
            None => true,
            Some(Value::Bool(b)) => *b,
            _ => {
                return Err(SchemaError::at(
                    path,
                    "only boolean additionalProperties is supported",
                ));
            }
        };
        if !additional && required.iter().any(|k| !properties.contains_key(k)) {
            return Err(SchemaError::at(path, "required property is forbidden"));
        }
        let items = o
            .get("items")
            .map(|x| Self::parse(x, &child(path, "items")).map(Box::new))
            .transpose()?;
        let (lo, hi) = match kind {
            Kind::Object => ("minProperties", "maxProperties"),
            Kind::Array => ("minItems", "maxItems"),
            Kind::String => ("minLength", "maxLength"),
            _ => ("", ""),
        };
        let min_len = bound(o.get(lo), path)?;
        let max_len = bound(o.get(hi), path)?;
        if min_len.zip(max_len).is_some_and(|(a, b)| a > b) {
            return Err(SchemaError::at(path, "inverted length bound"));
        }
        let min = number(o.get("minimum"), path)?;
        let max = number(o.get("maximum"), path)?;
        if min.zip(max).is_some_and(|(a, b)| a > b) {
            return Err(SchemaError::at(path, "inverted numeric bound"));
        }
        let allowed = o
            .get("enum")
            .map(|v| {
                v.as_array()
                    .filter(|a| !a.is_empty())
                    .cloned()
                    .ok_or_else(|| SchemaError::at(path, "enum must be a nonempty array"))
            })
            .transpose()?;
        Ok(Self {
            kind,
            properties,
            required,
            additional,
            items,
            min_len,
            max_len,
            min,
            max,
            allowed,
        })
    }
    fn validate(&self, v: &Value, path: &str) -> Result<()> {
        let typ = match self.kind {
            Kind::Object => v.is_object(),
            Kind::Array => v.is_array(),
            Kind::String => v.is_string(),
            Kind::Integer => {
                v.as_i64().is_some()
                    || v.as_u64().is_some()
                    || v.as_f64().is_some_and(|n| n.is_finite() && n.fract() == 0.)
            }
            Kind::Number => v.is_number(),
            Kind::Boolean => v.is_boolean(),
            Kind::Null => v.is_null(),
        };
        if !typ {
            return Err(SchemaError::at(path, "wrong JSON type"));
        }
        if self.allowed.as_ref().is_some_and(|a| !a.contains(v)) {
            return Err(SchemaError::at(path, "not in enum"));
        }
        let length = match v {
            Value::Object(o) => Some(o.len()),
            Value::Array(a) => Some(a.len()),
            Value::String(s) => Some(s.chars().count()),
            _ => None,
        };
        if length.is_some_and(|n| {
            self.min_len.is_some_and(|lo| n < lo) || self.max_len.is_some_and(|hi| n > hi)
        }) {
            return Err(SchemaError::at(path, "length outside allowed bounds"));
        }
        if let Some(n) = v.as_f64()
            && (self.min.is_some_and(|lo| n < lo) || self.max.is_some_and(|hi| n > hi))
        {
            return Err(SchemaError::at(path, "number outside allowed bounds"));
        }
        if let Some(o) = v.as_object() {
            for k in &self.required {
                if !o.contains_key(k) {
                    return Err(SchemaError::at(&child(path, k), "required property absent"));
                }
            }
            for (k, x) in o {
                if let Some(s) = self.properties.get(k) {
                    s.validate(x, &child(path, k))?
                } else if !self.additional {
                    return Err(SchemaError::at(
                        &child(path, k),
                        "additional property forbidden",
                    ));
                }
            }
        }
        if let (Some(a), Some(s)) = (v.as_array(), &self.items) {
            for (i, x) in a.iter().enumerate() {
                s.validate(x, &child(path, &i.to_string()))?
            }
        }
        Ok(())
    }
}
