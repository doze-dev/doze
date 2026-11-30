//! Protobuf: `.proto` text (proto2 and proto3) read by a parser of its own (`ast`), linked with its imports and
//! checked by the language's rules (`link`), stored as Confluent prints it (`print`), compared by Confluent's rules
//! with its sentences (`compat`); and schemas sent as a base64 `FileDescriptorProto` (`desc`), as
//! confluent-kafka's serializers register them. No third-party Protobuf crate: what Confluent answers is its own
//! printing and its own rules, which a compiler library does not give, and `protox` with `prost-reflect` would weigh
//! more than the rest of the registry.

mod ast;
mod codec;
mod compat;
mod desc;
mod encode;
mod lex;
mod link;
mod normalize;
mod print;
mod serialize;
mod wkt;

use std::any::Any;

use crate::format::{CompatReason, ParsedSchema, ResolvedRef, Role, SchemaFormat, SchemaType};

/// The Protobuf language.
#[derive(Debug, Clone, Copy, Default)]
pub struct Protobuf;

/// A Protobuf schema the registry has read.
#[derive(Debug)]
pub struct ProtobufSchema {
    stored: String,
    /// The text normalized as Confluent normalizes it (`normalize`).
    normalized: String,
    pool: link::Pool,
    /// The schema's own file among the pool's (its imports come before it).
    file: usize,
}

/// Why text is not a schema: where (a byte offset, when known) and what.
#[derive(Debug)]
pub(crate) struct Error {
    at: Option<u32>,
    msg: String,
    syntax: bool,
}

impl Error {
    fn syntax(at: u32, msg: &str) -> Self {
        Self {
            at: Some(at),
            msg: msg.to_owned(),
            syntax: true,
        }
    }

    fn at(at: u32, msg: String) -> Self {
        Self {
            at: Some(at),
            msg,
            syntax: false,
        }
    }

    fn plain(msg: String) -> Self {
        Self {
            at: None,
            msg,
            syntax: false,
        }
    }

    /// The message with its line and column in `src`, as Confluent words a syntax error (`Syntax error in :1:28:`).
    fn render(&self, src: &str) -> String {
        let Some(at) = self.at else {
            return self.msg.clone();
        };
        let before = src.get(..at as usize).unwrap_or(src);
        let line = before.matches('\n').count() + 1;
        let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        let kind = if self.syntax { "Syntax error in " } else { "" };
        format!("{kind}:{line}:{col}: {}", self.msg)
    }
}

impl SchemaFormat for Protobuf {
    fn kind(&self) -> SchemaType {
        SchemaType::Protobuf
    }

    /// The comparison walks messages once each: linear in depth, so the text needs no bound before it is read (the
    /// parser bounds nesting itself).
    fn bounded_depth(&self) -> bool {
        false
    }

    fn parse(&self, text: &str, refs: &[ResolvedRef]) -> Result<Box<dyn ParsedSchema>, String> {
        parse(text, refs).map(|s| Box::new(s) as Box<dyn ParsedSchema>)
    }
}

/// Reads `text`: `.proto` text, or failing that a base64 `FileDescriptorProto`. `refs` are the files it may import, by
/// the names the references give them.
///
/// # Errors
/// Neither reading gives a schema; the message is about the text (or about the descriptor, when it is one).
// fuzz:parser protobuf_schema
pub fn parse(text: &str, refs: &[ResolvedRef]) -> Result<ProtobufSchema, String> {
    let sources: Vec<(&str, &str)> = refs
        .iter()
        .map(|r| (r.name.as_str(), r.text.as_str()))
        .collect();
    let err = match read(text, &sources) {
        Ok(s) => return Ok(s),
        Err(e) => e,
    };
    match desc::descriptor_text(text) {
        Some(t) => read(&t, &sources),
        None => Err(err),
    }
}

/// The one rule Confluent's parser words as a syntax error.
const REQUIRED_IN_PROTO3: &str = "'required' label forbidden in proto3 field declarations";

fn read(text: &str, sources: &[(&str, &str)]) -> Result<ProtobufSchema, String> {
    let ast =
        ast::parse(text).map_err(|e| format!("Could not parse Protobuf - {}", e.render(text)))?;
    let pool = link::link(text, &ast, sources).map_err(|e| {
        if e.ends_with(REQUIRED_IN_PROTO3) {
            format!("Could not parse Protobuf - Syntax error in {e}")
        } else {
            e
        }
    })?;
    let file = pool.files.len().saturating_sub(1);
    // Confluent normalizes every schema it checks (`ProtobufSchema.validate`), so a type its resolution does not find
    // refuses the schema whether or not it is to be normalized.
    let deps: Vec<ast::File> = sources
        .iter()
        .filter_map(|(_, t)| ast::parse(t).ok())
        .chain(wkt::all().filter_map(|t| ast::parse(t).ok()))
        .collect();
    let normalized = normalize::normalize(text, &ast, &deps)?;
    Ok(ProtobufSchema {
        stored: print::print(text, &ast),
        normalized,
        pool,
        file,
    })
}

impl ProtobufSchema {
    /// The schema as Confluent answers it for `?format=serialized`: the base64 of the `FileDescriptorProto` it builds
    /// from the stored text (`serialize`).
    #[must_use]
    pub fn serialized(&self) -> String {
        let bytes = ast::parse(&self.stored)
            .map(|f| serialize::descriptor(&self.stored, &f))
            .unwrap_or_default();
        kafka_auth::crypto::base64::encode(&bytes)
    }

    /// The full name of the message a value's message indexes name (`[0]` is the first message of the file, `[1, 0]`
    /// the first message nested in the second), as Confluent's serializers number them.
    #[must_use]
    pub fn message_at(&self, indexes: &[usize]) -> Option<&str> {
        let (first, rest) = indexes.split_first()?;
        let mut m = self
            .pool
            .msg(*self.pool.files.get(self.file)?.msgs.get(*first)?)?;
        for i in rest {
            m = self.pool.msg(*m.nested.get(*i)?)?;
        }
        Some(&m.full)
    }
}

impl ParsedSchema for ProtobufSchema {
    /// Confluent's printing, or with `normalize` its normalized text (`normalize`).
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
        compat::can_read(
            (&self.pool, self.file),
            (&writer.pool, writer.file),
            reader_is,
            writer_is,
        )
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn decode(&self, body: &[u8]) -> Result<crate::codec::Decoded, String> {
        let (json, message) = codec::decode(&self.pool, self.file, body)?;
        Ok(crate::codec::Decoded {
            json,
            message: Some(message),
            mismatch: None,
        })
    }

    fn encode(&self, value: &crate::json::Json) -> Result<Vec<u8>, String> {
        codec::encode(&self.pool, self.file, value)
    }

    fn sample(&self) -> crate::json::Json {
        self.pool
            .files
            .get(self.file)
            .and_then(|f| f.msgs.first())
            .and_then(|i| self.pool.msg(*i))
            .map_or_else(
                || crate::json::Json::Object(Vec::new()),
                |m| encode::sample(&self.pool, m, 0),
            )
    }
}

#[cfg(test)]
mod tests;
