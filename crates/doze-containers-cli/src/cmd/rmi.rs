//! `rmi IMAGE…`: an image's name taken away, and the image with its last one (`image.remove`). One that a container uses
//! stays, and the containers are named.

use super::Run;
use crate::args::RmiArgs;
use crate::out::{Done, Outcome, Render, doc, list};
use crate::paint::Paint;
use crate::place::{self, Conn};
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::{ErrorCode, Fault};
use doze_containers_view::problem::{self, Problem};
use doze_containers_view::{Line, stock};
use serde_json::{Value, json};

/// The images that went, by the names they were given.
struct Gone(Vec<String>);

impl Render for Gone {
    fn human(&self, p: Paint) -> String {
        let line = |n: &String| Line::new().dim("· ").text(n.clone()).dim(" removed");
        p.block(&self.0.iter().map(line).collect::<Vec<_>>())
    }

    fn doc(&self) -> Value {
        let one = |n: &String| doc("Removed", json!({"image": n}));
        match self.0.as_slice() {
            [n] => one(n),
            all => list(all.iter().map(one).collect()),
        }
    }
}

/// The engine's refusal, with the containers that use the image when that is why.
fn refused(conn: &mut Conn, f: &Fault, name: &str, x: &Run<'_, '_>) -> Problem {
    match f.code {
        ErrorCode::NotFound => stock::no_such_image(name, x.inv),
        ErrorCode::Conflict => {
            let images = match conn.call(Op::ImageList) {
                Ok(Answer::Images(i)) => i,
                _ => Vec::new(),
            };
            let all = conn.containers().unwrap_or_default();
            let users = stock::users_of(name, &images, &all);
            stock::image_in_use(name, &users, x.inv).unwrap_or_else(|| problem::fault(f))
        }
        _ => problem::fault(f),
    }
}

pub(crate) fn rmi(x: &mut Run<'_, '_>, a: &RmiArgs) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let (mut gone, mut first) = (Vec::new(), None);
    for name in &a.images {
        let op = Op::ImageRemove {
            image: name.clone(),
        };
        match conn.try_call(op) {
            Ok(_) => gone.push(name.clone()),
            Err(f) => {
                let p = refused(&mut conn, &f, name, x);
                match first {
                    None => first = Some(p),
                    // The first refusal ends the run; the others are said as they come.
                    Some(_) => {
                        let _ = write!(x.io.err, "{}", crate::out::problem(&p, x.mode.err()));
                    }
                }
            }
        }
    }
    match (gone.is_empty(), first) {
        (true, Some(p)) => Err(p),
        (_, problem) => Ok(Done {
            view: crate::out::View::of(Gone(gone)),
            problem,
        }),
    }
}
