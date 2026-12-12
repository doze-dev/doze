//! A container's files as a person browses them (`container.files`, `container.read`): the calls, and how their
//! refusals are told apart.

pub use doze_containers_proto::files::{ASLEEP, LIST_MOST, READ_MOST};
use doze_containers_proto::{ErrorCode, Fault};

/// Whether `fault` is an engine's refusal of an op it does not know: an engine built before the op. Such an
/// engine cannot read the request at all and says so as `invalid`, naming the unknown op.
#[must_use]
pub fn unknown_op(fault: &Fault) -> bool {
    fault.code == ErrorCode::Invalid && fault.message.contains("unknown variant")
}

/// Whether `fault` is the refusal of a request that would have had to wake the VM and did not carry `wake`.
#[must_use]
pub fn asleep(fault: &Fault) -> bool {
    fault.code == ErrorCode::Conflict && fault.message.starts_with(ASLEEP)
}

#[cfg(unix)]
mod calls {
    use doze_containers_proto::control::{Answer, Op};
    use doze_containers_proto::files::{DirListing, FileChunk};
    use doze_containers_proto::{ErrorCode, Fault};

    use crate::Client;

    fn unexpected(op: &str, answer: &Answer) -> Fault {
        Fault::new(
            ErrorCode::Protocol,
            format!("the engine answered {op} with {answer:?}"),
        )
    }

    impl Client {
        /// `container.files`: the entries of the directory `path` of `container`. Wakes nothing unless `wake`.
        ///
        /// # Errors
        /// The engine's refusal: [`super::asleep`] while the VM sleeps, [`super::unknown_op`] from an engine
        /// built before the op, `not-found` for a path that is not there, `invalid` for one that is no directory.
        pub fn files(
            &mut self,
            container: &str,
            path: &str,
            wake: bool,
        ) -> Result<DirListing, Fault> {
            let op = Op::ContainerFiles {
                container: container.to_owned(),
                path: path.to_owned(),
                most: None,
                wake,
            };
            match self.call(op)? {
                Answer::Files(listing) => Ok(listing),
                other => Err(unexpected("container.files", &other)),
            }
        }

        /// `container.read`: `length` bytes of the regular file `path` of `container` from `offset` (at most
        /// [`doze_containers_proto::files::READ_MOST`]). Wakes nothing unless `wake`.
        ///
        /// # Errors
        /// As [`Client::files`]; `invalid` for anything that is not a regular file.
        pub fn read(
            &mut self,
            container: &str,
            path: &str,
            (offset, length): (u64, u32),
            wake: bool,
        ) -> Result<FileChunk, Fault> {
            let op = Op::ContainerRead {
                container: container.to_owned(),
                path: path.to_owned(),
                offset,
                length,
                wake,
            };
            match self.call(op)? {
                Answer::Chunk(chunk) => Ok(chunk),
                other => Err(unexpected("container.read", &other)),
            }
        }
    }
}
