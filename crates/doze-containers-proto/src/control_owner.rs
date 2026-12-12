//! Who keeps a container: a doze stack, a Compose project, or no one. The engine computes it once, from the labels
//! ([`Owner::of`]), and sends it with every container; a client reads [`crate::control::ContainerView::owner`] and
//! never looks at the labels for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::labels;

/// Who made a container and keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum Owner {
    /// A stack of a `doze.hcl`: doze's stack daemon made it ([`labels::STACK`]). The stack starts, stops and
    /// sleeps it, and keeps its data; no clean-up takes it.
    DozeStack {
        /// The stack's name.
        stack: String,
        /// The block it was made from ([`labels::BLOCK`]); absent on a container made before the label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        block: Option<String>,
    },
    /// A Compose project ([`labels::COMPOSE_PROJECT`]). Compose makes and removes it; to doze it is a container
    /// like one run by hand, grouped by its project.
    Compose {
        /// The project's name.
        project: String,
        /// Its service ([`labels::COMPOSE_SERVICE`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        service: Option<String>,
    },
    /// No one: run by hand. Also what an engine that does not say reads as.
    #[default]
    None,
}

impl Owner {
    /// The owner these labels say: a doze stack's label first (a stack's container may carry Compose's too), then
    /// Compose's, else no one. The engine's rule, called by the engine alone.
    #[must_use]
    pub fn of(labels: &BTreeMap<String, String>) -> Self {
        if let Some(stack) = labels.get(labels::STACK) {
            return Self::DozeStack {
                stack: stack.clone(),
                block: labels.get(labels::BLOCK).cloned(),
            };
        }
        match labels.get(labels::COMPOSE_PROJECT) {
            Some(project) => Self::Compose {
                project: project.clone(),
                service: labels.get(labels::COMPOSE_SERVICE).cloned(),
            },
            None => Self::None,
        }
    }

    /// The doze stack's name, for a stack's container.
    #[must_use]
    pub fn stack(&self) -> Option<&str> {
        match self {
            Self::DozeStack { stack, .. } => Some(stack),
            _ => None,
        }
    }

    /// Whether no one owns it.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn of(pairs: &[(&str, &str)]) -> Owner {
        Owner::of(
            &pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    /// Every combination of the two labels, with and without the second label of each.
    #[test]
    fn the_owner_of_every_combination_of_labels() {
        let stack = Owner::DozeStack {
            stack: "shop".into(),
            block: Some("api".into()),
        };
        let table: [(&[(&str, &str)], Owner); 6] = [
            (&[], Owner::None),
            (&[("other", "x")], Owner::None),
            (
                &[(labels::STACK, "shop"), (labels::BLOCK, "api")],
                stack.clone(),
            ),
            (
                &[(labels::STACK, "shop")],
                Owner::DozeStack {
                    stack: "shop".into(),
                    block: None,
                },
            ),
            (
                &[
                    (labels::COMPOSE_PROJECT, "blog"),
                    (labels::COMPOSE_SERVICE, "web"),
                ],
                Owner::Compose {
                    project: "blog".into(),
                    service: Some("web".into()),
                },
            ),
            (
                &[
                    (labels::COMPOSE_PROJECT, "blog"),
                    (labels::STACK, "shop"),
                    (labels::BLOCK, "api"),
                ],
                stack,
            ),
        ];
        for (labels, want) in table {
            assert_eq!(of(labels), want, "{labels:?}");
        }
    }

    #[test]
    fn owners_round_trip_and_absent_is_none() {
        for owner in [
            Owner::None,
            of(&[(labels::STACK, "shop"), (labels::BLOCK, "api")]),
            of(&[(labels::COMPOSE_PROJECT, "blog")]),
        ] {
            let line = serde_json::to_string(&owner).unwrap();
            assert_eq!(serde_json::from_str::<Owner>(&line).unwrap(), owner);
        }
        assert_eq!(
            serde_json::to_string(&of(&[(labels::STACK, "shop")])).unwrap(),
            r#"{"kind":"doze-stack","stack":"shop"}"#
        );
    }
}
