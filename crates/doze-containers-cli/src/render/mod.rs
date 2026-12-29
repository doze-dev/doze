//! Each result, drawn once for a person (from `doze-containers-view`'s lines) and once as its `doze/v2` document.
//! The kinds: `Engine`, `Container` (in a `List`), `Disk`, `Reclaim`, `Checks`, `DockerEnv`, `DefaultSocket`,
//! `DockerContext`, `EngineInstall`, `LogLine`, and `Error`.

mod asked;
pub(crate) mod checks;
pub(crate) mod container;
pub(crate) mod disk;
pub(crate) mod engine;
pub(crate) mod socket;
pub(crate) mod terminal_list;
pub(crate) mod verbs;
pub(crate) mod volumes;
