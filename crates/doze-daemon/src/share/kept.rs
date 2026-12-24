//! A container's settings as the record has them. Those that this doze cannot read (another one wrote them, or a hand)
//! stop that container alone, and stay in the file as they are until a project says its own in their place.

use doze_config::SharedSettings;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Kept {
    Read(Box<SharedSettings>),
    /// `why` quotes nothing of them: there may be a value of `env` in any place.
    Unread {
        said: Value,
        why: String,
    },
}

impl Default for Kept {
    fn default() -> Kept {
        SharedSettings::default().into()
    }
}

impl From<SharedSettings> for Kept {
    fn from(settings: SharedSettings) -> Kept {
        Kept::Read(Box::new(settings))
    }
}

/// Never what could not be read.
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Kept::Read(s) => s.fmt(f),
            Kept::Unread { why, .. } => write!(f, "Unread({why:?})"),
        }
    }
}

impl Serialize for Kept {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Kept::Read(settings) => settings.serialize(s),
            Kept::Unread { said, .. } => said.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Kept {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Kept, D::Error> {
        Ok(Kept::of(Value::deserialize(d)?))
    }
}

impl Kept {
    fn of(said: Value) -> Kept {
        let read = serde_json::from_value::<SharedSettings>(said.clone());
        let read = read.map_err(|_| "this doze does not know them".to_owned());
        match read.and_then(|s| s.check().map(|()| s)) {
            Ok(settings) => settings.into(),
            Err(why) => Kept::Unread { said, why },
        }
    }

    /// They, or why nothing is made with them.
    pub(super) fn read(&self) -> Result<&SharedSettings, String> {
        match self {
            Kept::Read(settings) => Ok(settings),
            Kept::Unread { why, .. } => Err(super::words::unread(why)),
        }
    }

    /// The image, as far as it can be told.
    pub(super) fn image(&self) -> &str {
        match self {
            Kept::Read(settings) => settings.image(),
            Kept::Unread { said, .. } => said
                .pointer("/container/image")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        }
    }

    /// What is enough of them to delete the container: its name comes from its own, and its volumes are named.
    pub(super) fn remains(&self) -> SharedSettings {
        let said = match self {
            Kept::Read(settings) => return (**settings).clone(),
            Kept::Unread { said, .. } => said,
        };
        let with = |volumes: &Value| {
            let made_of =
                serde_json::json!({"container": {"image": "deleted", "volumes": volumes}});
            serde_json::from_value::<SharedSettings>(made_of).ok()
        };
        let volumes = said.pointer("/container/volumes").and_then(with);
        volumes
            .filter(|s| s.check().is_ok())
            .or_else(|| with(&Value::Array(Vec::new())))
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
