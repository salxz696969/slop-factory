//! With a bare repo in a temporary folder and a small web server instead of GitHub. Nothing here may ever
//! name the real repo.

use super::*;
use std::io::{Read, Write};
use std::process::Command;

const REVIEW_TEXT: &str = r#"{"format":1,"checkedAt":"2026-12-28T06:00:00Z","reviewed":"v0.1.19","releases":[
{"version":"v0.1.9","date":"2026-12-20","url":"","verdict":"Old.","items":[]},
{"version":"v0.1.19","date":"2026-12-27","url":"","verdict":"Two.","items":[
{"id":"one","title":"One","what":"a","why":"b","advice":"worth","size":"small","commits":["abc1234"],"files":["x"]},
{"id":"two","title":"Two\u202e","what":"a","why":"b","advice":"strange","size":7,"commits":[],"files":[]},
{"id":"one","title":"Again"},{"title":"No id"}]}]}"#;

struct Lab {
    base: PathBuf,
    upstream: Arc<Upstream>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Answers every question with this until the test ends.
fn web(status: &'static str, body: &str) -> String {
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/review", door.local_addr().unwrap());
    let body = body.to_owned();
    std::thread::spawn(move || {
        for mut guest in door.incoming().flatten() {
            let _ = guest.read(&mut [0; 4096]);
            let head = format!(
                "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}",
                body.len()
            );
            let _ = write!(guest, "{head}\r\n\r\n{body}");
        }
    });
    address
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let mut git = Command::new("git");
    for (name, value) in [("NAME", "Owner"), ("EMAIL", "owner@example.invalid")] {
        git.env(format!("GIT_AUTHOR_{name}"), value);
        git.env(format!("GIT_COMMITTER_{name}"), value);
    }
    let done = git.current_dir(folder).args(arguments).output().unwrap();
    let problem = String::from_utf8_lossy(&done.stderr).into_owned();
    assert!(done.status.success(), "{arguments:?}: {problem}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

impl Lab {
    fn with(review: &str) -> Self {
        let base = std::env::temp_dir().join(time::uuid());
        let repo = base.join("repo.git");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "--bare"]);
        git(&repo, &["config", "uploadpack.allowFilter", "true"]);
        let tree = git(&repo, &["write-tree"]);
        let main = git(&repo, &["commit-tree", "-m", "start", &tree]);
        git(&repo, &["update-ref", "refs/heads/main", &main]);
        // As an address, because Git copies plain folders in another way.
        let address = format!("file://{}", repo.display());
        let upstream = Arc::new(Upstream::new(review, &address, Duration::ZERO));
        Lab { base, upstream }
    }

    fn new() -> Self {
        Lab::with(&web("200 OK", REVIEW_TEXT))
    }

    fn folder(&self) -> PathBuf {
        self.base.join("data")
    }

    fn repo(&self) -> PathBuf {
        self.base.join("repo.git")
    }

    fn ask(&self, asked: Value) -> Value {
        self.upstream
            .carry_out(&self.folder(), &asked)
            .unwrap()
            .unwrap()
            .0
    }

    fn choose(&self, id: &str, state: Value) -> Value {
        self.ask(json!({ "op": "choose", "id": id, "state": state }))
    }

    async fn look(&self) -> Value {
        self.upstream.look(&self.folder(), true).await;
        self.ask(json!({ "op": "look" }))
    }

    /// The queue on the branch as `id:state`.
    fn queue(&self) -> Vec<String> {
        let text = git(
            &self.repo(),
            &["show", &format!("{}:{}", branch::BRANCH, branch::QUEUE)],
        );
        let file: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["format"], 1);
        let name = |it: &Value| {
            format!(
                "{}:{}",
                it["id"].as_str().unwrap(),
                it["state"].as_str().unwrap()
            )
        };
        file["items"].as_array().unwrap().iter().map(name).collect()
    }

    fn commits(&self) -> usize {
        let count = git(&self.repo(), &["rev-list", "--count", branch::BRANCH]);
        count.parse().unwrap()
    }

    /// Somebody else writes a file on the branch.
    fn put(&self, name: &str, text: &str) {
        let (work, repo) = (self.base.join("work"), self.repo());
        if work.exists() {
            git(&work, &["pull", "-q"]);
        } else {
            let from = repo.to_str().unwrap();
            git(
                &self.base,
                &["clone", "-q", "-b", branch::BRANCH, from, "work"],
            );
        }
        std::fs::write(work.join(name), text).unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "other"]);
        git(&work, &["push", "-q"]);
    }

    fn progress(&self, id: &str, state: &str) {
        let items = json!([{ "id": id, "state": state, "at": "", "branch": "", "commit": "", "note": "No." }]);
        self.put(
            branch::PROGRESS,
            &json!({ "format": 1, "items": items }).to_string(),
        );
    }
}

#[test]
fn a_review_is_cleaned_and_the_newest_release_is_first() {
    let review = files::review(REVIEW_TEXT).unwrap();
    assert_eq!(versions(&review), ["v0.1.19", "v0.1.9"]);
    let items: Vec<_> = list(&review["releases"][0], "items").collect();
    assert_eq!(items.len(), 2);
    assert_eq!(items[1]["title"], "Two");
    assert_eq!(
        (&items[1]["advice"], &items[1]["size"]),
        (&json!("maybe"), &json!(""))
    );
    assert_eq!(files::review(r#"{"format":2}"#), Err(Unusable::Newer));
    for text in [
        "",
        "[]",
        r#"{"format":1}"#,
        r#"{"format":1,"releases":[{}]}"#,
    ] {
        assert_eq!(files::review(text), Err(Unusable::Damaged), "{text}");
    }
}

#[tokio::test]
async fn a_choice_is_kept_at_once_sent_and_taken_back() {
    let lab = Lab::new();
    let seen = lab.look().await;
    assert_eq!(
        (&seen["new"], &seen["reviewTrouble"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(lab.ask(json!({ "op": "seen" }))["new"], false);
    // Looking alone makes no branch.
    assert_eq!(git(&lab.repo(), &["branch", "--list", "cloud/*"]), "");

    let chosen = lab.choose("two", json!("queued"));
    assert_eq!(
        (&chosen["choices"][0]["id"], &chosen["waiting"]),
        (&json!("two"), &json!(["two"]))
    );
    lab.choose("one", json!("dismissed"));
    let sent = lab.look().await;
    assert_eq!(
        (&sent["waiting"], &sent["sendTrouble"]),
        (&json!([]), &Value::Null)
    );
    assert_eq!(lab.queue(), ["two:queued", "one:dismissed"]);
    assert_eq!(
        git(
            &lab.repo(),
            &["log", "-1", "--format=%an %ae %cn %ce", branch::BRANCH]
        ),
        "Owner owner@example.invalid Owner owner@example.invalid"
    );
    // The branch starts by itself and has nothing else in it.
    assert_eq!(lab.commits(), 1);
    assert_eq!(
        git(
            &lab.repo(),
            &["ls-tree", "-r", "--name-only", branch::BRANCH]
        ),
        branch::QUEUE
    );

    // What changes nothing makes no commit.
    lab.choose("two", json!("queued"));
    lab.look().await;
    assert_eq!(lab.commits(), 1);

    lab.choose("two", Value::Null);
    lab.choose("one", json!("queued"));
    assert_eq!(lab.look().await["choices"].as_array().unwrap().len(), 1);
    assert_eq!(lab.queue(), ["one:queued"]);
}

#[tokio::test]
async fn work_that_has_begun_is_not_taken_back() {
    let lab = Lab::new();
    lab.look().await;
    lab.choose("one", json!("queued"));
    lab.choose("two", json!("queued"));
    lab.look().await;
    // The click comes before this computer knows that the work has begun.
    lab.progress("one", "working");
    assert_eq!(lab.choose("one", Value::Null)["refused"], Value::Null);
    lab.choose("two", Value::Null);
    let after = lab.look().await;
    assert_eq!(lab.queue(), ["one:queued"]);
    assert_eq!(
        (&after["choices"][0]["id"], &after["waiting"]),
        (&json!("one"), &json!([]))
    );
    assert_eq!(after["progress"][0]["state"], "working");
    assert_eq!(lab.choose("one", Value::Null)["refused"], "begun");
    // The file of the other task is still there, and a damaged one does not replace what was known.
    assert!(
        git(&lab.repo(), &["ls-tree", "--name-only", branch::BRANCH]).contains(branch::PROGRESS)
    );
    lab.put(branch::PROGRESS, "{");
    let after = lab.look().await;
    assert_eq!(
        (&after["progress"][0]["state"], &after["progressTrouble"]),
        (&json!("working"), &json!("damaged"))
    );
}

#[tokio::test]
async fn without_internet_a_choice_waits() {
    let mut lab = Lab::new();
    lab.look().await;
    let away = lab.base.join("away.git");
    std::fs::rename(lab.repo(), &away).unwrap();
    // Nobody listens there any more.
    let nobody = {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", door.local_addr().unwrap())
    };
    let address = lab.upstream.repo.clone();
    lab.upstream = Arc::new(Upstream::new(&nobody, &address, Duration::ZERO));
    lab.choose("one", json!("queued"));
    let after = lab.look().await;
    assert_eq!(
        (&after["reviewTrouble"], &after["sendTrouble"]),
        (&json!("offline"), &json!("offline"))
    );
    assert_eq!(after["waiting"], json!(["one"]));
    assert_eq!(after["review"]["releases"][0]["version"], "v0.1.19");
    std::fs::rename(away, lab.repo()).unwrap();
    // Also after a new start of the program.
    lab.upstream = Arc::new(Upstream::new(&nobody, &address, Duration::ZERO));
    assert_eq!(lab.look().await["waiting"], json!([]));
    assert_eq!(lab.queue(), ["one:queued"]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_push_that_github_refuses_leaves_the_choice_here() {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new();
    lab.look().await;
    lab.choose("one", json!("queued"));
    let hook = lab.repo().join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let after = lab.look().await;
    assert_eq!(
        (&after["sendTrouble"], &after["waiting"]),
        (&json!("refused"), &json!(["one"]))
    );
    std::fs::remove_file(hook).unwrap();
    assert_eq!(lab.look().await["sendTrouble"], Value::Null);
    assert_eq!(lab.queue(), ["one:queued"]);
}

#[tokio::test]
async fn whoever_was_faster_keeps_their_choices() {
    let lab = Lab::new();
    lab.look().await;
    lab.choose("one", json!("queued"));
    lab.look().await;
    let branch = Branch {
        folder: lab.folder().join("queue.git"),
        address: lab.upstream.repo.clone(),
    };
    // Another copy of the app sends between the question and the push.
    let old = branch.tips().await.unwrap();
    let other = json!({ "id": "two", "state": "dismissed", "at": "2026-12-28T06:00:00.000Z" });
    let mine: Value = serde_json::from_str(&git(
        &lab.repo(),
        &["show", &format!("{}:{}", branch::BRANCH, branch::QUEUE)],
    ))
    .unwrap();
    let both = json!({ "format": 1, "items": [mine["items"][0], other] });
    lab.put(branch::QUEUE, &both.to_string());
    assert_eq!(branch.send(&old, "{}").await, Ok(false));
    assert_eq!(lab.queue(), ["one:queued", "two:dismissed"]);
    // A full look takes both.
    lab.choose("one", json!("dismissed"));
    let after = lab.look().await;
    assert_eq!(lab.queue(), ["two:dismissed", "one:dismissed"]);
    assert_eq!(after["choices"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn two_windows_choose_at_the_same_moment() {
    let lab = Lab::new();
    lab.look().await;
    let clicks = ["one", "two"].map(|id| {
        let (upstream, folder) = (lab.upstream.clone(), lab.folder());
        std::thread::spawn(move || {
            let click = json!({ "op": "choose", "id": id, "state": "queued" });
            upstream.carry_out(&folder, &click).unwrap();
        })
    });
    clicks.into_iter().for_each(|click| click.join().unwrap());
    lab.upstream.clone().start(lab.folder(), false);
    lab.upstream.clone().start(lab.folder(), false);
    while lab.ask(json!({ "op": "seen" }))["waiting"] != json!([]) {
        tokio::task::yield_now().await;
    }
    let mut queue = lab.queue();
    queue.sort();
    assert_eq!(queue, ["one:queued", "two:queued"]);
    assert_eq!(lab.commits(), 1);
}

#[tokio::test]
async fn files_of_a_newer_version_are_left_alone() {
    let mut lab = Lab::new();
    lab.look().await;
    lab.choose("one", json!("queued"));
    lab.look().await;
    let newer = r#"{"format":2,"things":[]}"#;
    lab.put(branch::QUEUE, newer);
    lab.choose("two", json!("queued"));
    let after = lab.look().await;
    assert_eq!(
        (&after["sendTrouble"], &after["waiting"]),
        (&json!("newer"), &json!(["two"]))
    );
    assert_eq!(
        git(
            &lab.repo(),
            &["show", &format!("{}:{}", branch::BRANCH, branch::QUEUE)]
        ),
        newer
    );

    // The same for the review, whose last good copy stays, and for the file on this computer.
    let address = lab.upstream.repo.clone();
    for (text, trouble) in [(newer, "newer"), ("<html>", "damaged")] {
        lab.upstream = Arc::new(Upstream::new(
            &web("200 OK", text),
            &address,
            Duration::ZERO,
        ));
        let after = lab.look().await;
        assert_eq!(after["reviewTrouble"], trouble);
        assert_eq!(after["review"]["releases"][0]["version"], "v0.1.19");
    }
    let file = lab.folder().join(KEPT);
    std::fs::write(&file, newer).unwrap();
    assert_eq!(lab.choose("one", Value::Null)["refused"], "newer");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[tokio::test]
async fn damaged_files_are_made_again_and_nothing_is_thrown_away() {
    let lab = Lab::new();
    lab.look().await;
    lab.choose("one", json!("queued"));
    lab.look().await;
    // The one on GitHub comes back from this computer with the next choice.
    lab.put(branch::QUEUE, "{");
    lab.choose("two", json!("dismissed"));
    lab.look().await;
    assert_eq!(lab.queue(), ["one:queued", "two:dismissed"]);
    // The one here comes back from GitHub, also with a clone that was cut off.
    std::fs::write(lab.folder().join(KEPT), "{").unwrap();
    std::fs::write(lab.folder().join("queue.git/config"), "[").unwrap();
    let after = lab.look().await;
    assert_eq!(
        (
            after["choices"].as_array().unwrap().len(),
            &after["sendTrouble"]
        ),
        (2, &Value::Null)
    );
    let names = std::fs::read_dir(lab.folder()).unwrap().flatten();
    let aside = |it: std::fs::DirEntry| {
        it.file_name()
            .to_string_lossy()
            .starts_with("choices-damaged-")
    };
    assert_eq!(names.map(aside).filter(|it| *it).count(), 1);
}

#[tokio::test]
async fn only_known_items_can_be_chosen() {
    let lab = Lab::with(&web("404 Not Found", ""));
    let empty = lab.look().await;
    assert_eq!(
        (&empty["review"], &empty["reviewTrouble"], &empty["new"]),
        (&Value::Null, &Value::Null, &json!(false))
    );
    assert_eq!(lab.choose("one", json!("queued"))["refused"], "unknown");
    let wrong = [
        json!({ "op": "choose", "id": "", "state": "queued" }),
        json!({ "op": "choose", "id": "one", "state": "working" }),
        json!({ "op": "other" }),
        json!([]),
    ];
    for asked in wrong {
        assert!(
            lab.upstream
                .carry_out(&lab.folder(), &asked)
                .unwrap()
                .is_none(),
            "{asked}"
        );
    }
    assert!(!lab.folder().join("queue.git/refs/queue").exists());
}

#[test]
fn github_is_asked_a_few_times_a_day() {
    let lab = Lab::new();
    let due = |asked: Value| {
        lab.upstream
            .carry_out(&lab.folder(), &asked)
            .unwrap()
            .unwrap()
            .1
    };
    let after = |minutes: i64, answered: bool| {
        let asked = time::now_ms() - minutes * MINUTE;
        save(
            &lab.folder(),
            &Kept {
                asked,
                answered,
                ..Kept::default()
            },
        )
        .unwrap();
    };
    let (quiet, opened) = (
        json!({ "op": "look" }),
        json!({ "op": "look", "opened": true }),
    );
    assert_eq!(due(quiet.clone()), Some(true));
    after(5 * 60, true);
    assert_eq!(
        (due(quiet.clone()), due(opened.clone())),
        (None, Some(true))
    );
    after(0, true);
    assert_eq!(due(opened), None);
    after(40, false);
    assert_eq!(due(quiet.clone()), Some(true));
    after(-600, true);
    assert_eq!(due(quiet), Some(true));
}
