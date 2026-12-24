//! Validates JSON against a JSON Schema (draft 7), with the keywords that the CycloneDX 1.6 schema uses.
//! Any other keyword panics, so a new schema cannot be checked less strictly than it says. `format` is an
//! annotation, as draft 7 allows.

use std::collections::HashMap;

use grep_matcher::Matcher;
use grep_regex::RegexMatcher;
use serde_json::Value;

/// The schema files by name: they refer to each other with it.
pub struct Schemas(pub HashMap<String, Value>);

impl Schemas {
    /// Every place where `doc` breaks the schema in `file`. Empty means valid.
    pub fn validate(&self, file: &str, doc: &Value) -> Vec<String> {
        let mut errors = vec![];
        self.check(file, &self.0[file], doc, "", &mut errors);
        errors
    }

    fn valid(&self, file: &str, schema: &Value, v: &Value) -> bool {
        let mut errors = vec![];
        self.check(file, schema, v, "", &mut errors);
        errors.is_empty()
    }

    fn check(&self, file: &str, schema: &Value, v: &Value, at: &str, errors: &mut Vec<String>) {
        let schema = match schema {
            Value::Bool(true) => return,
            Value::Bool(false) => return errors.push(format!("{at}: is not allowed")),
            schema => schema.as_object().expect("a schema is an object or a boolean"),
        };
        // Draft 7 ignores what is next to a $ref.
        if let Some(target) = schema.get("$ref") {
            let (name, pointer) = target.as_str().unwrap().split_once('#').unwrap_or((target.as_str().unwrap(), ""));
            let file = if name.is_empty() { file } else { name };
            let target = self.0[file].pointer(pointer).unwrap_or_else(|| panic!("{file} has no {pointer}"));
            return self.check(file, target, v, at, errors);
        }
        let list = |s: &Value| s.as_array().unwrap().clone();
        let mut fail = |ok: bool, why: String| {
            if !ok {
                errors.push(format!("{at}: {why}"));
            }
        };
        // Schemas for parts of the value, or for the same value: checked after the borrow of `errors` ends.
        let mut parts: Vec<(&Value, &Value, String)> = vec![];
        for (keyword, s) in schema {
            let limit = s.as_f64().unwrap_or_default();
            match keyword.as_str() {
                "$schema" | "$id" | "$comment" | "title" | "description" | "examples" | "default" | "definitions" | "deprecated"
                | "meta:enum" | "format" => {}
                "type" => fail(is_type(s.as_str().expect("one type"), v), format!("is not of type {s}")),
                "const" => fail(v == s, format!("is not {s}")),
                "enum" => fail(list(s).contains(v), format!("{v} is not one of the allowed values")),
                "pattern" => {
                    let regex = RegexMatcher::new(s.as_str().unwrap()).expect("a valid pattern");
                    let ok = v.as_str().is_none_or(|t| regex.is_match(t.as_bytes()).unwrap());
                    fail(ok, format!("{v} does not match {s}"));
                }
                "minLength" => fail(v.as_str().is_none_or(|t| t.chars().count() as f64 >= limit), format!("is shorter than {s}")),
                "maxLength" => fail(v.as_str().is_none_or(|t| t.chars().count() as f64 <= limit), format!("is longer than {s}")),
                "minimum" => fail(v.as_f64().is_none_or(|n| n >= limit), format!("is less than {s}")),
                "maximum" => fail(v.as_f64().is_none_or(|n| n <= limit), format!("is more than {s}")),
                "minItems" => fail(v.as_array().is_none_or(|a| a.len() as f64 >= limit), format!("has fewer than {s} items")),
                "maxItems" => fail(v.as_array().is_none_or(|a| a.len() as f64 <= limit), format!("has more than {s} items")),
                "uniqueItems" => {
                    let ok = v.as_array().is_none_or(|a| a.iter().enumerate().all(|(i, x)| !a[..i].contains(x)));
                    fail(ok || s == false, "has the same item twice".into());
                }
                "required" => {
                    for name in list(s) {
                        fail(v.as_object().is_none_or(|o| o.contains_key(name.as_str().unwrap())), format!("has no {name}"));
                    }
                }
                "properties" => {
                    for (name, s) in s.as_object().unwrap() {
                        parts.extend(v.get(name).map(|v| (s, v, format!("{at}/{name}"))));
                    }
                }
                "additionalProperties" => {
                    let known = schema.get("properties").and_then(Value::as_object);
                    let others = v.as_object().into_iter().flatten().filter(|(name, _)| !known.is_some_and(|k| k.contains_key(*name)));
                    parts.extend(others.map(|(name, v)| (s, v, format!("{at}/{name}"))));
                }
                "items" => {
                    for (i, item) in v.as_array().into_iter().flatten().enumerate() {
                        // A list has one schema per place, and additionalItems for the rest.
                        let s = match s.as_array() {
                            Some(places) => places.get(i).or(schema.get("additionalItems")),
                            None => Some(s),
                        };
                        parts.extend(s.map(|s| (s, item, format!("{at}/{i}"))));
                    }
                }
                "additionalItems" => assert!(schema["items"].is_array()),
                "allOf" => parts.extend(s.as_array().unwrap().iter().map(|s| (s, v, at.to_string()))),
                "anyOf" => fail(list(s).iter().any(|s| self.valid(file, s, v)), "fits none of the allowed forms".into()),
                "oneOf" => {
                    let fitting = list(s).iter().filter(|s| self.valid(file, s, v)).count();
                    fail(fitting == 1, format!("fits {fitting} of the allowed forms, not one"));
                }
                "if" => {
                    if self.valid(file, s, v) {
                        parts.extend(schema.get("then").map(|s| (s, v, at.to_string())));
                    }
                }
                "then" => assert!(schema.contains_key("if")),
                other => panic!("the schema uses {other}, which this check does not know"),
            }
        }
        for (schema, v, at) in parts {
            self.check(file, schema, v, &at, errors);
        }
    }
}

fn is_type(name: &str, v: &Value) -> bool {
    match name {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.as_f64().is_some_and(|n| n.fract() == 0.0),
        other => panic!("unknown type {other}"),
    }
}
