//! Parts made, kept and deleted in a stand-in for a container: what is in it, what is on the record and what is said.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::share::inside::Tail;
use doze_config::shared_image::SharedImage;
use doze_fs::sim::{Cut, DataCut, NameCut, SimFs};
use std::collections::BTreeSet;
use std::sync::mpsc;

/// How the next commands of a stack go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Goes {
    Well,
    /// It ends with a code, after saying this.
    Fails(String),
    /// It is killed at its limit.
    Late,
    /// It is cut off with its work done, or not.
    Cut {
        done: bool,
    },
}

/// A server with a part for each stack: its password.
#[derive(Debug, Default)]
struct Server {
    data: Mutex<String>,
    has: Mutex<BTreeMap<String, String>>,
    goes: Mutex<BTreeMap<String, Goes>>,
    /// Commands wait here until told, by stack.
    gates: Mutex<BTreeMap<String, mpsc::Receiver<()>>>,
    ran: Mutex<Vec<String>>,
    /// The stacks whose commands run now; one twice is the failure looked for.
    running: Mutex<BTreeSet<String>>,
    /// The next question which data it holds waits until told.
    unheard: Mutex<Option<mpsc::Receiver<()>>>,
}

impl Inside for Server {
    fn data(&self) -> Result<String, String> {
        let gate = self.unheard.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        Ok(self.data.lock().unwrap().clone())
    }

    fn run(&self, command: &str, env: Vec<String>, _limit: Duration) -> Result<(), Ended> {
        let of = |name: &str| {
            let all = env.iter().find_map(|v| v.strip_prefix(&format!("{name}=")));
            all.unwrap().to_owned()
        };
        let (stack, password) = (of("STACK"), of("PASSWORD"));
        assert!(
            self.running.lock().unwrap().insert(stack.clone()),
            "two commands at once for {stack}"
        );
        self.ran
            .lock()
            .unwrap()
            .push(format!("{command} {stack} {}", of("NUMBER")));
        let gate = self.gates.lock().unwrap().remove(&stack);
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        std::thread::sleep(Duration::from_millis(2));
        let goes = self
            .goes
            .lock()
            .unwrap()
            .get(&stack)
            .cloned()
            .unwrap_or(Goes::Well);
        if matches!(goes, Goes::Well | Goes::Cut { done: true }) {
            let mut has = self.has.lock().unwrap();
            match command {
                "drop" => {
                    has.remove(&stack);
                }
                _ => {
                    has.insert(stack.clone(), password.clone());
                }
            }
        }
        self.running.lock().unwrap().remove(&stack);
        match goes {
            Goes::Well => Ok(()),
            Goes::Fails(said) => Err(Ended::Code {
                code: 3,
                said: said.replace("PASSWORD", &password),
            }),
            Goes::Late => Err(Ended::Late {
                said: "waiting".into(),
            }),
            Goes::Cut { .. } => Err(Ended::Cut("it was cut off".into())),
        }
    }
}

impl Server {
    fn new() -> Arc<Server> {
        let s = Server::default();
        *s.data.lock().unwrap() = "d1".into();
        Arc::new(s)
    }

    fn goes(&self, stack: &str, how: Goes) {
        self.goes.lock().unwrap().insert(stack.into(), how);
    }

    /// The next command of `stack` waits until what this answers is used or dropped.
    fn gate(&self, stack: &str) -> mpsc::Sender<()> {
        let (tx, rx) = mpsc::channel();
        self.gates.lock().unwrap().insert(stack.into(), rx);
        tx
    }

    /// Its volume was deleted and made again.
    fn emptied(&self, data: &str) {
        *self.data.lock().unwrap() = data.into();
        self.has.lock().unwrap().clear();
    }

    fn password(&self, stack: &str) -> Option<String> {
        self.has.lock().unwrap().get(stack).cloned()
    }

    fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *self.ran.lock().unwrap())
    }
}

const STATE: &str = "/s";
const KEY: &str = "db-1";

fn disk() -> SimFs {
    let fs = SimFs::new();
    fs.create_dir(Path::new(STATE)).unwrap();
    fs.sync_dir(Path::new("/")).unwrap();
    fs
}

fn limits() -> Limits {
    Limits {
        command: Duration::from_millis(300),
        gone: Duration::from_millis(100),
        serving: Duration::from_millis(200),
    }
}

fn per_stack(setup: Option<&str>, remove: Option<&str>) -> PerStack {
    PerStack {
        setup: setup.map(str::to_owned),
        remove: remove.map(str::to_owned),
        url: "db://$STACK:$PASSWORD@$HOST:$PORT/$NUMBER".into(),
        numbers: Some(15),
    }
}

fn with(fs: &SimFs, server: &Arc<Server>, per_stack: Option<PerStack>) -> Parts<SimFs> {
    let p = Parts::new(fs.clone(), Path::new(STATE), limits());
    p.put(Sharing {
        container: KEY.into(),
        image: "db:1".into(),
        per_stack,
        url: String::new(),
        inside: server.clone(),
        shown: Shown::by(|t| t.replace("root-secret", "${var.root}")),
    });
    p
}

fn parts(fs: &SimFs, server: &Arc<Server>) -> Parts<SimFs> {
    with(fs, server, Some(per_stack(Some("make"), Some("drop"))))
}

/// A project: its stack, and a folder, which is the same one by its name and need not be there.
fn who(stack: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("dzd-parts-{stack}-{}", std::process::id()));
    (stack.into(), dir.to_string_lossy().into_owned())
}

async fn join(p: &Parts<SimFs>, stack: &str) -> Result<ShareView, String> {
    let image = SharedImage::read("db:1").unwrap();
    let entered = p.enter(&image, Some(15), who(stack)).await?;
    assert_eq!(entered.key, KEY);
    p.told(KEY, who(stack), "db.shared.doze:5432".into()).await
}

/// As `share.ready` does it, with the container ready.
async fn ready(p: &Parts<SimFs>, stack: &str) -> Result<ShareView, String> {
    join(p, stack).await?;
    let since = p.since(KEY, stack);
    p.make(KEY, who(stack), "db.shared.doze:5432".into(), since)
        .await
}

fn password_in(told: &ShareView) -> String {
    let url = &told.url;
    let (_, rest) = url.split_once("//").unwrap();
    let (user, _) = rest.split_once('@').unwrap();
    user.split_once(':').unwrap().1.to_owned()
}

fn user(p: &Parts<SimFs>, stack: &str) -> UsedBy {
    p.used_by(KEY)
        .into_iter()
        .find(|u| u.stack == stack)
        .unwrap()
}

#[tokio::test]
async fn a_part_is_made_once_and_its_url_opens_it() {
    let (fs, server) = (disk(), Server::new());
    let p = parts(&fs, &server);
    let joined = join(&p, "shop").await.unwrap();
    assert_eq!(joined.made, "");
    assert!(!user(&p, "shop").made);
    assert!(server.ran().is_empty(), "a join wakes and runs nothing");
    let told = ready(&p, "shop").await.unwrap();
    assert_eq!(told.url, joined.url);
    assert_eq!(server.password("shop"), Some(password_in(&told)));
    assert_eq!(password_in(&told).len(), 32);
    assert!(!told.made.is_empty() && user(&p, "shop").made);
    assert_eq!(ready(&p, "shop").await.unwrap(), told);
    p.serve(KEY).await;
    // Also in a daemon started afterwards.
    assert_eq!(ready(&parts(&fs, &server), "shop").await.unwrap(), told);
    assert_eq!(server.ran(), ["make shop 1"]);
}

#[tokio::test]
async fn without_a_setup_it_is_made_at_once_and_without_per_stack_it_has_no_url() {
    let server = Server::new();
    let p = with(&disk(), &server, Some(per_stack(None, None)));
    assert!(!ready(&p, "shop").await.unwrap().made.is_empty());
    let p = with(&disk(), &server, None);
    let told = ready(&p, "shop").await.unwrap();
    assert!(!told.made.is_empty() && told.url.is_empty());
    assert!(server.ran().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_asks_at_once_run_one_setup_for_each_stack() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    let asks: Vec<_> = (0..24)
        .map(|i| {
            let p = p.clone();
            tokio::spawn(async move { ready(&p, ["shop", "blog", "wiki"][i % 3]).await })
        })
        .collect();
    let mut told = BTreeSet::new();
    for a in asks {
        told.insert(a.await.unwrap().unwrap().url);
    }
    assert_eq!(told.len(), 3);
    assert_eq!(server.ran().len(), 3);
}

#[tokio::test]
async fn a_setup_that_fails_says_why_without_a_secret_and_is_tried_when_it_is_asked_again() {
    let (fs, server) = (disk(), Server::new());
    let p = parts(&fs, &server);
    server.goes("shop", Goes::Fails("no role\nPASSWORD root-secret".into()));
    let why = ready(&p, "shop").await.unwrap_err();
    assert!(
        why.contains("its setup ended with code 3: no role; *** ${var.root}"),
        "{why}"
    );
    let u = user(&p, "shop");
    assert_eq!((u.made, &u.why), (false, &why));
    let kept = parts(&fs, &server);
    assert_eq!(user(&kept, "shop").why, why, "it is on the record");
    server.goes("shop", Goes::Well);
    ready(&p, "shop").await.unwrap();
    assert_eq!(user(&p, "shop").why, "");
}

#[tokio::test]
async fn a_setup_that_was_killed_at_its_limit_says_so() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    server.goes("shop", Goes::Late);
    let why = ready(&p, "shop").await.unwrap_err();
    assert!(
        why.contains("its setup did not end within 0s: waiting"),
        "{why}"
    );
    assert_eq!(user(&p, "shop").why, why);
}

/// The start's own try failed while the ask that started it waited: the ask answers that, and runs nothing twice.
#[tokio::test]
async fn an_ask_takes_the_answer_of_the_try_it_waited_for() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    join(&p, "shop").await.unwrap();
    server.goes("shop", Goes::Fails("no".into()));
    let since = p.since(KEY, "shop");
    p.serve(KEY).await;
    let told = p.make(KEY, who("shop"), String::new(), since).await;
    assert!(told.unwrap_err().contains("code 3"));
    assert_eq!(server.ran().len(), 1);
    ready(&p, "shop").await.unwrap_err();
    assert_eq!(server.ran().len(), 1, "a new ask is a new try");
}

/// One that hangs, one that fails: neither keeps another stack, nor the container's start, waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_stacks_trouble_is_not_anothers() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    for s in ["hang", "fail", "shop"] {
        join(&p, s).await.unwrap();
    }
    server.goes("fail", Goes::Fails("no".into()));
    let held = server.gate("hang");
    let began = std::time::Instant::now();
    p.serve(KEY).await;
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "it waited for the one that hangs"
    );
    assert!(user(&p, "shop").made && !user(&p, "hang").made && !user(&p, "fail").made);
    ready(&p, "blog").await.unwrap();
    // It is said to have failed though it cannot be killed; its turn stays with it, so nothing else runs for it.
    let asked = {
        let p = p.clone();
        tokio::spawn(async move { ready(&p, "hang").await })
    };
    tokio::time::sleep(limits().command + limits().gone * 3).await;
    assert!(user(&p, "hang").why.contains("did not end within"));
    assert!(!asked.is_finished());
    drop(held);
    assert!(
        asked
            .await
            .unwrap()
            .unwrap_err()
            .contains("did not end within")
    );
    ready(&p, "hang").await.unwrap();
}

#[tokio::test]
async fn an_engine_that_does_not_answer_holds_no_start_up() {
    let (fs, server) = (disk(), Server::new());
    let p = parts(&fs, &server);
    join(&p, "shop").await.unwrap();
    let (answer, gate) = mpsc::channel();
    *server.unheard.lock().unwrap() = Some(gate);
    let served = tokio::time::timeout(Duration::from_secs(5), p.serve(KEY)).await;
    if served.is_err() {
        drop(answer);
        panic!("the start waited for the engine");
    }
    assert_eq!(server.password("shop"), None);
    // Once it does answer, the part is made all the same.
    answer.send(()).unwrap();
    for _ in 0..500 {
        if server.password("shop").is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the part was not made");
}

#[tokio::test]
async fn data_that_is_new_is_a_new_making_and_a_new_text_is_not() {
    let (fs, server) = (disk(), Server::new());
    let p = parts(&fs, &server);
    let first = ready(&p, "shop").await.unwrap();
    server.emptied("d2");
    p.serve(KEY).await;
    let second = ready(&p, "shop").await.unwrap();
    assert_ne!(second.made, first.made);
    assert_eq!(second.url, first.url);
    assert_eq!(server.password("shop"), Some(password_in(&first)));
    // The person edits `setup`: it runs again on the same data, and the data is still the stack's.
    let p = with(&fs, &server, Some(per_stack(Some("make2"), Some("drop"))));
    assert!(!user(&p, "shop").made);
    assert_eq!(ready(&p, "shop").await.unwrap().made, second.made);
    assert_eq!(server.ran(), ["make shop 1", "make shop 1", "make2 shop 1"]);
}

#[tokio::test]
async fn all_data_reset_makes_every_part_again() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    let before = ready(&p, "shop").await.unwrap();
    server.has.lock().unwrap().clear();
    p.data_is_new(KEY).await.unwrap();
    assert!(!user(&p, "shop").made);
    assert_ne!(ready(&p, "shop").await.unwrap().made, before.made);
    assert!(server.password("shop").is_some());
}

/// One part is deleted and made again while another stack's is being made: neither sees the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_is_of_one_part_alone() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    let (shop, blog) = (
        ready(&p, "shop").await.unwrap(),
        ready(&p, "blog").await.unwrap(),
    );
    server.ran();
    join(&p, "wiki").await.unwrap();
    let gate = server.gate("wiki");
    let working = {
        let p = p.clone();
        tokio::spawn(async move { ready(&p, "wiki").await })
    };
    p.may_reset(KEY, who("shop")).await.unwrap();
    p.reset(KEY, "shop", false).await.unwrap();
    drop(gate);
    working.await.unwrap().unwrap();
    let after = ready(&p, "shop").await.unwrap();
    assert_ne!(after.made, shop.made);
    assert_eq!(after.url, shop.url);
    assert_eq!(ready(&p, "blog").await.unwrap(), blog);
    let ran = server.ran();
    let of = |s: &str| {
        ran.iter()
            .filter(|r| r.contains(s))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(of("shop"), ["drop shop 1", "make shop 1"]);
    assert!(of("blog").is_empty());
}

#[tokio::test]
async fn a_forgotten_part_gives_its_number_back_and_no_other_does() {
    let server = Server::new();
    let p = parts(&disk(), &server);
    let (shop, _) = (
        ready(&p, "shop").await.unwrap(),
        ready(&p, "blog").await.unwrap(),
    );
    p.reset(KEY, "shop", true).await.unwrap();
    assert_eq!(server.password("shop"), None);
    assert!(p.used_by(KEY).iter().all(|u| u.stack != "shop"));
    let wiki = ready(&p, "wiki").await.unwrap();
    assert!(wiki.url.ends_with("/1"));
    // The same name again is a stranger to the old one: another password, another number.
    let again = ready(&p, "shop").await.unwrap();
    assert_ne!(password_in(&again), password_in(&shop));
    assert!(again.url.ends_with("/3"));
}

#[tokio::test]
async fn a_remove_that_fails_keeps_the_part_to_be_removed_and_its_number() {
    let (fs, server) = (disk(), Server::new());
    let p = parts(&fs, &server);
    ready(&p, "shop").await.unwrap();
    server.goes("shop", Goes::Fails("in use".into()));
    let why = p.reset(KEY, "shop", true).await.unwrap_err();
    assert!(
        why.contains("was not removed: its remove ended with code 3: in use"),
        "{why}"
    );
    let u = user(&p, "shop");
    assert!(!u.made && u.why == why);
    assert!(ready(&p, "blog").await.unwrap().url.ends_with("/2"));
    server.goes("shop", Goes::Well);
    // A daemon started later goes on with it at the container's next start.
    let p = parts(&fs, &server);
    p.serve(KEY).await;
    for _ in 0..200 {
        if p.used_by(KEY).iter().all(|u| u.stack != "shop") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(p.used_by(KEY).iter().all(|u| u.stack != "shop"));
    assert_eq!(server.password("shop"), None);
}

#[tokio::test]
async fn what_cannot_be_reset_is_refused_before_anything_changes() {
    let (fs, server) = (disk(), Server::new());
    let p = with(&fs, &server, Some(per_stack(Some("make"), None)));
    let why = p.may_reset(KEY, who("shop")).await.unwrap_err();
    assert_eq!(why, "shop has nothing in the shared db-1");
    let told = ready(&p, "shop").await.unwrap();
    let why = p.may_reset(KEY, who("shop")).await.unwrap_err();
    assert!(why.contains("cannot delete one project's data"), "{why}");
    let stranger = ("shop".into(), who("blog").1);
    assert!(p.may_reset(KEY, stranger).await.is_err());
    assert_eq!(ready(&p, "shop").await.unwrap(), told);
}

#[tokio::test]
async fn a_command_that_is_cut_off_is_due_as_it_was() {
    for done in [false, true] {
        let server = Server::new();
        let p = parts(&disk(), &server);
        server.goes("shop", Goes::Cut { done });
        let why = ready(&p, "shop").await.unwrap_err();
        assert!(why.contains("did not run to its end"), "{why}");
        assert_eq!(user(&p, "shop").why, "", "it is no failure of the setup's");
        server.goes("shop", Goes::Well);
        ready(&p, "shop").await.unwrap();
        assert!(server.password("shop").is_some());
    }
}

#[tokio::test]
async fn a_record_that_cannot_be_read_stops_everything_but_the_container() {
    let (fs, server) = (disk(), Server::new());
    let file = Path::new(STATE).join(crate::share::store::FILE);
    doze_fs::fs::write_durably(&fs, &file, b"{\"db-1\": {").unwrap();
    let p = parts(&fs, &server);
    assert!(
        join(&p, "shop")
            .await
            .unwrap_err()
            .contains("cannot be read")
    );
    assert!(p.may_reset(KEY, who("shop")).await.is_err());
    p.serve(KEY).await;
    assert!(p.used_by(KEY).is_empty() && server.ran().is_empty());
    assert_eq!(fs.contents(&file).unwrap(), b"{\"db-1\": {");
}

/// Everything a stack does with its part, as far as the daemon lets it.
async fn story(p: &Parts<SimFs>) -> Vec<ShareView> {
    let mut told = Vec::new();
    for _ in 0..2 {
        let (Ok(shop), Ok(blog)) = (ready(p, "shop").await, ready(p, "blog").await) else {
            return told;
        };
        told.extend([shop, blog]);
        if p.reset(KEY, "shop", false).await.is_err() || p.reset(KEY, "blog", true).await.is_err() {
            return told;
        }
    }
    told
}

/// The daemon stopped, or the power cut, after every single operation of the disk, and each command cut off with its
/// work done and not: started again, every stack gets what it was told before, it opens, and nobody has another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_at_any_operation_it_goes_on_from_the_record() {
    let whole = {
        let fs = disk();
        let before = fs.ops();
        assert_eq!(story(&parts(&fs, &Server::new())).await.len(), 4);
        fs.ops() - before
    };
    assert!(whole > 40, "{whole}");
    let cuts = [
        (DataCut::Drop, NameCut::Durable),
        (DataCut::Keep, NameCut::Volatile),
        (DataCut::Pages, NameCut::Random),
    ];
    for ops in 0..=whole {
        for how in 0..=cuts.len() {
            let (fs, server) = (disk(), Server::new());
            fs.halt_after(ops);
            let told = story(&parts(&fs, &server)).await;
            let fs = match cuts.get(how) {
                Some((data, names)) => fs.power_cut(Cut {
                    data: *data,
                    names: *names,
                    seed: ops,
                }),
                None => fs.process_restart(),
            };
            let p = parts(&fs, &server);
            p.serve(KEY).await;
            let at = format!("after {ops} of {whole}, cut {how}");
            let mut numbers = BTreeSet::new();
            for (i, s) in ["shop", "blog"].into_iter().enumerate() {
                let now = ready(&p, s).await.unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(server.password(s), Some(password_in(&now)), "{at}: {s}");
                let url = now.url;
                numbers.insert(url.rsplit('/').next().unwrap().to_owned());
                // shop was never forgotten: what it was told holds.
                if let (0, Some(first)) = (i, told.first()) {
                    assert_eq!(first.url, url, "{at}");
                }
            }
            assert_eq!(numbers.len(), 2, "{at}");
        }
    }
}

#[test]
fn a_tail_leaves_out_the_line_it_cut() {
    let mut t = Tail::default();
    t.push(b"first\nsecond\n");
    assert_eq!(t.text(), "first\nsecond\n");
    t.push(&vec![b'x'; Tail::MOST - 5]);
    assert!(t.text().starts_with("xxx"), "{}", t.text().len());
    t.push(&vec![b'x'; Tail::MOST]);
    assert_eq!(t.text(), "", "the start of its only line is gone");
}
