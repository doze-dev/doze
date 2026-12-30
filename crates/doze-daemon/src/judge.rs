//! `judge`: a first start that runs is asked what its block in doze.hcl asks by now, before a `doze up` restarts the daemon
//! for that edit and cuts it (`crate::container::judged_again`). Nothing is stopped or started by it, and the daemon goes
//! on with the block as it was.

use crate::Daemon;
use crate::container::{ContainerPlanner, JudgedAgain};
use crate::unary::failed;
use doze_control::{Response, fault, judged};
use std::path::PathBuf;

pub(crate) async fn judge(d: &Daemon, name: &str) -> Response {
    let Some(block) = d.container(name).filter(|_| d.inner.host.is_none()) else {
        let what = format!("{name} is no container of this stack");
        return failed(&what, fault::NOT_FOUND);
    };
    // Whoever deletes or replaces its data has the name.
    let _claim = match d.claim(name, "looked at") {
        Ok(claim) => claim,
        Err(why) => return failed(&why, ""),
    };
    let (owned, its) = (d.clone(), name.to_owned());
    let told = crate::share::AsTold::of(&d.inner.uses);
    let read = move || {
        let live = owned.inner.live.as_ref();
        let live = live.ok_or("this daemon cannot read doze.hcl again")?;
        let env = live.env().clone();
        let cfg = crate::entry::load(live.config(), live.version(), live.catalog(), env, &told)?;
        let now = cfg.instance(&its).filter(|i| i.enabled);
        Ok(now.and_then(|i| ContainerPlanner::new(&cfg, i, PathBuf::new())))
    };
    let judged = match d.heavy(read).await.and_then(|now| now) {
        Ok(Some(now)) => {
            let judged = doze_os::task::apart("look", move || block.judged_again(&now)).await;
            judged.and_then(|said| said)
        }
        Ok(None) => Ok(JudgedAgain::Another),
        Err(why) => Err(why),
    };
    let (result, lines) = match judged {
        Ok(JudgedAgain::Another) => (judged::ANOTHER, Vec::new()),
        Ok(JudgedAgain::Finished) => (judged::FINISHED, Vec::new()),
        Ok(JudgedAgain::NotYet(why)) => (judged::NOT_YET, vec![why]),
        Err(why) => return failed(&why, ""),
    };
    Response {
        ok: true,
        result: result.to_owned(),
        lines,
        ..Response::default()
    }
}
