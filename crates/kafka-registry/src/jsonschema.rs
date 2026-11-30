//! JSON Schema, read and compared as Confluent's registry does, written here (no validator library: the two
//! candidates cost 1.3 to 1.9 MB).
//!
//! - `doc`: the schema and the schemas its references reach, each a document with its own names and draft.
//! - `check`: whether each is a valid schema of its draft (the meta-schema, keyword by keyword; references resolve).
//! - `node`: the form Confluent compares, references followed.
//! - `compat`: Confluent's structural compatibility rules and sentences.
//!
//! The stored text is the schema as written, compacted (Confluent's Jackson writes it back without spaces).

mod check;
mod compat;
mod doc;
mod instance;
mod node;
mod number;

use std::any::Any;

use crate::format::{CompatReason, ParsedSchema, ResolvedRef, Role, SchemaFormat, SchemaType};
use crate::json::Json;

/// The JSON Schema language.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonSchema;

/// A JSON Schema the registry has read.
#[derive(Debug)]
pub struct ParsedJsonSchema {
    stored: String,
    /// The stored text with every object's keys sorted: `?normalize=true`.
    normalized: String,
    arena: node::Arena,
}

impl SchemaFormat for JsonSchema {
    fn kind(&self) -> SchemaType {
        SchemaType::Json
    }

    fn parse(&self, text: &str, refs: &[ResolvedRef]) -> Result<Box<dyn ParsedSchema>, String> {
        parse(text, refs).map(|s| Box::new(s) as Box<dyn ParsedSchema>)
    }
}

/// Reads `text` with the schemas `refs` reach (dependencies first).
///
/// # Errors
/// The text or a reference is not JSON, not a valid schema of its draft, or uses a reference that reaches nothing.
// fuzz:parser json_schema
pub fn parse(text: &str, refs: &[ResolvedRef]) -> Result<ParsedJsonSchema, String> {
    let docs = doc::Docs::read(text, refs)?;
    if let Some(d) = docs.doc(0) {
        finite(&d.json, "#").map_err(|e| format!("Invalid JSON Schema: {e}"))?;
    }
    check::check(&docs).map_err(|e| format!("Invalid JSON Schema: {e}"))?;
    let arena = node::load(&docs).map_err(|e| format!("Invalid JSON Schema: {e}"))?;
    let root = docs.doc(0).map(|d| &d.json).ok_or("no schema")?;
    Ok(ParsedJsonSchema {
        stored: stored_text(root, false),
        normalized: stored_text(root, true),
        arena,
    })
}

/// Refuses a number Jackson reads as an infinite `double` (one whose exponent a `BigDecimal` cannot hold), anywhere in
/// the schema: Confluent's loader (everit, for drafts 4 to 7) refuses a non-finite number (recorded by
/// tools/registry-diff, `json-schema-huge-numbers`). Confluent's 2019-09 and 2020-12 loader takes it and stores the
/// string `"Infinity"` in its place; this registry refuses it there too.
fn finite(v: &Json, at: &str) -> Result<(), String> {
    match v {
        Json::Raw(r) => match crate::json::java_reads(r) {
            Some(crate::json::JavaRead::Infinite { .. }) => Err(format!(
                "{at}: {} is past the largest number a Java double holds",
                truncate(r)
            )),
            _ => Ok(()),
        },
        Json::Array(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(i, x)| finite(x, &format!("{at}/{i}"))),
        Json::Object(m) => m.iter().try_for_each(|(k, x)| {
            finite(
                x,
                &format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")),
            )
        }),
        Json::Str(_) => Ok(()),
    }
}

/// A number quoted in a refusal, cut to 64 bytes.
fn truncate(r: &str) -> String {
    if r.len() <= 64 {
        return r.to_owned();
    }
    let mut end = 64;
    while !r.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &r[..end])
}

/// The text Confluent stores: compact, an object's repeated key once (its last value, where the key first was, as
/// Jackson reads it), a number with a fraction or exponent as Java's `BigDecimal` writes it (`1e2` is `1E+2`). With
/// `sort` (`?normalize=true`) every object's keys are in order, as Confluent normalizes a JSON Schema (recorded by
/// tools/registry-diff).
fn stored_text(v: &Json, sort: bool) -> String {
    fn redo(v: &Json, sort: bool) -> Json {
        match v {
            Json::Object(_) => {
                let mut m: Vec<(String, Json)> = doc::members(v)
                    .into_iter()
                    .map(|(k, x)| (k.to_owned(), redo(x, sort)))
                    .collect();
                if sort {
                    m.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
                }
                Json::Object(m)
            }
            Json::Array(items) => Json::Array(items.iter().map(|x| redo(x, sort)).collect()),
            // Normalizing reads the stored text again (Confluent's sorted mapper), so a `-0.0` becomes `0.0`.
            Json::Raw(r) if sort => {
                Json::Raw(crate::json::java_number(&crate::json::java_number(r)))
            }
            Json::Raw(r) => Json::Raw(crate::json::java_number(r)),
            Json::Str(s) => Json::Str(s.clone()),
        }
    }
    redo(v, sort).to_text()
}

impl ParsedSchema for ParsedJsonSchema {
    fn canonical(&self, normalize: bool) -> String {
        if normalize {
            self.normalized.clone()
        } else {
            self.stored.clone()
        }
    }

    fn can_read(
        &self,
        writer: &dyn ParsedSchema,
        reader_is: Role,
        writer_is: Role,
    ) -> Vec<CompatReason> {
        let Some(writer) = writer.as_any().downcast_ref::<Self>() else {
            return Vec::new();
        };
        compat::changes(&writer.arena, &self.arena)
            .into_iter()
            .map(|c| {
                let description =
                    compat::describe(c.kind, &c.path, reader_is.word(), writer_is.word());
                // The closing quote is Confluent's own: a double quote opens the description and a single one
                // closes it (recorded: json-reasons.json).
                let text = format!("{{errorType:\"{}\", description:\"{description}'}}", c.kind);
                CompatReason {
                    kind: c.kind.to_owned(),
                    path: c.path,
                    description,
                    info: String::new(),
                    text,
                }
            })
            .collect()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    /// A JSON Schema payload is JSON text: it is read, checked against the schema, and shown as it is. A value that does
    /// not fit is still shown, with why (the caller decides), so this answers only text that is not JSON.
    fn decode(&self, body: &[u8]) -> Result<crate::codec::Decoded, String> {
        let text = std::str::from_utf8(body).map_err(|e| format!("the body is not UTF-8 ({e})"))?;
        let json = Json::parse(text).map_err(|e| format!("the body is not JSON ({e})"))?;
        Ok(crate::codec::Decoded {
            mismatch: instance::check(&self.arena, &json).err(),
            json,
            message: None,
        })
    }

    fn encode(&self, value: &Json) -> Result<Vec<u8>, String> {
        instance::check(&self.arena, value)?;
        Ok(value.to_text().into_bytes())
    }

    fn sample(&self) -> Json {
        instance::sample(&self.arena, self.arena.root(), 0)
    }
}

#[cfg(test)]
mod tests;
