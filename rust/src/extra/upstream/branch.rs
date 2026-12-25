//! The branch with the queue, in a small bare clone of its own. It holds nothing that is not on GitHub
//! or in `choices.json`, so it can be made again at any time. No checkout of the owner is touched.

use crate::extra::process::{Finished, Limits, command, run};
use crate::files::own_repository;
use std::path::PathBuf;
use std::time::Duration;

pub const BRANCH: &str = "cloud/upstream-queue";
pub const QUEUE: &str = "UPSTREAM-QUEUE.json";
pub const PROGRESS: &str = "UPSTREAM-PROGRESS.json";
const LIMITS: Limits = Limits {
    time: Duration::from_secs(90),
    bytes: 4 * 1024 * 1024,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// GitHub does not answer.
    Offline,
    /// GitHub answers, but does not let this computer write.
    Refused,
    /// The queue was written by a newer version of this app.
    Newer,
    /// Git is missing, or does something unexpected.
    Git,
}

pub struct Branch {
    pub folder: PathBuf,
    pub address: String,
}

/// What GitHub has now.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tips {
    pub queue: Option<String>,
    main: Option<String>,
}

impl Branch {
    async fn git(
        &self,
        arguments: &[&str],
        input: Option<&str>,
        who: Option<&[String; 2]>,
    ) -> Result<Finished, Trouble> {
        let mut git = command("git", &self.folder);
        own_repository(&mut git);
        // Nobody sees a question here, so a missing sign-in has to be an answer.
        git.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_NO_LAZY_FETCH", "1")
            // The time zone would be public.
            .env("TZ", "UTC");
        for name in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
            git.env_remove(name);
        }
        if let Some([name, email]) = who {
            git.env("GIT_AUTHOR_NAME", name)
                .env("GIT_AUTHOR_EMAIL", email)
                .env("GIT_COMMITTER_NAME", name)
                .env("GIT_COMMITTER_EMAIL", email);
        }
        // Only the sign-in of the laptop counts here, not its hooks, signatures and habits.
        for setting in [
            "core.hooksPath=no-hooks",
            "push.gpgSign=false",
            "push.followTags=false",
            "gc.auto=0",
            "maintenance.auto=false",
        ] {
            git.args(["-c", setting]);
        }
        git.args(arguments);
        match run(git, input.map(str::as_bytes), LIMITS).await {
            Ok(Some(done)) => Ok(done),
            Ok(None) => Err(Trouble::Offline),
            Err(_) => Err(Trouble::Git),
        }
    }

    /// The output of a command that has no reason to fail.
    async fn told(&self, arguments: &[&str], input: Option<&str>) -> Result<String, Trouble> {
        let done = self.git(arguments, input, None).await?;
        match done.code {
            Some(0) => Ok(done.text()),
            _ => Err(Trouble::Git),
        }
    }

    async fn prepare(&self) -> Result<(), Trouble> {
        if self.folder.join("HEAD").is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.folder).map_err(|_| Trouble::Git)?;
        self.told(&["init", "--quiet", "--bare", "--template=", "."], None)
            .await
            .map(drop)
    }

    pub async fn tips(&self) -> Result<Tips, Trouble> {
        self.prepare().await?;
        let branch = format!("refs/heads/{BRANCH}");
        let ask = ["ls-remote", &self.address, &branch, "refs/heads/main"];
        let done = self.git(&ask, None, None).await?;
        if done.code != Some(0) {
            // A clone that was cut off stops this as well.
            self.told(&["rev-parse", "--git-dir"], None).await?;
            return Err(Trouble::Offline);
        }
        let text = done.text();
        let tip = |name: &str| {
            let lines = text.lines().filter_map(|line| line.split_once('\t'));
            let mut lines = lines.filter(|(_, found)| *found == name);
            lines.next().map(|(tip, _)| tip.to_owned())
        };
        Ok(Tips {
            queue: tip(&branch),
            main: tip("refs/heads/main"),
        })
    }

    async fn has(&self, tip: &str) -> Result<bool, Trouble> {
        let object = format!("{tip}^{{commit}}");
        Ok(self
            .git(&["cat-file", "-e", &object], None, None)
            .await?
            .code
            == Some(0))
    }

    /// The two files of the branch at this commit. A file that is missing is `None`.
    pub async fn files(&self, tip: &str) -> Result<[Option<String>; 2], Trouble> {
        if !self.has(tip).await? {
            let line = format!("+refs/heads/{BRANCH}:refs/queue");
            let fetch = ["fetch", "--quiet", "--depth=1", "--no-tags"];
            let fetch = [&fetch[..], &[&self.address, &line]].concat();
            self.told(&fetch, None).await?;
            // Another commit can have come since the question; the caller asks again then.
            if !self.has(tip).await? {
                return Err(Trouble::Offline);
            }
        }
        let names = self
            .told(&["ls-tree", "-z", "--name-only", tip], None)
            .await?;
        let mut files = [None, None];
        for (file, name) in files.iter_mut().zip([QUEUE, PROGRESS]) {
            if names.split('\0').any(|found| found == name) {
                let place = format!("{tip}:{name}");
                *file = Some(self.told(&["cat-file", "blob", &place], None).await?);
            }
        }
        Ok(files)
    }

    /// The name and email of the newest commit on `main`, which are public already. Never those that
    /// Git on this computer would use.
    async fn who(&self, tips: &Tips) -> Result<[String; 2], Trouble> {
        let main = tips.main.as_deref().ok_or(Trouble::Git)?;
        if !self.has(main).await? {
            // Only the commit, without the files of the whole project. That is a setting of a remote, so
            // it has one of its own and the queue is still fetched whole.
            let remote = format!("remote.main.url={}", self.address);
            let fetch = ["-c", &remote, "fetch", "--quiet", "--depth=1", "--no-tags"];
            let what = ["--filter=tree:0", "main", "+refs/heads/main:refs/main"];
            self.told(&[&fetch[..], &what].concat(), None).await?;
        }
        let show = ["show", "--no-patch", "--no-show-signature"];
        let show = [&show[..], &["--format=%an%x00%ae", "refs/main"]].concat();
        let text = self.told(&show, None).await?;
        match text.trim_end().split_once('\0') {
            Some((name, email)) if !name.is_empty() && !email.is_empty() => {
                Ok([name.to_owned(), email.to_owned()])
            }
            _ => Err(Trouble::Git),
        }
    }

    /// Puts the queue on top of the branch, and starts the branch if there is none. `false` means that
    /// somebody else was faster. Never by force.
    pub async fn send(&self, tips: &Tips, queue: &str) -> Result<bool, Trouble> {
        let who = self.who(tips).await?;
        let blob = self
            .told(&["hash-object", "-w", "--stdin"], Some(queue))
            .await?;
        let mut tree = format!("100644 blob {}\t{QUEUE}\0", blob.trim());
        if let Some(tip) = &tips.queue {
            // All else on the branch stays as it is.
            let list = self.told(&["ls-tree", "-z", tip], None).await?;
            for line in list.split_terminator('\0') {
                if line.split_once('\t').is_none_or(|(_, name)| name != QUEUE) {
                    tree.push_str(line);
                    tree.push('\0');
                }
            }
        }
        let tree = self.told(&["mktree", "-z"], Some(&tree)).await?;
        let mut commit = vec![
            "commit-tree",
            "-m",
            "Queue for the rewrite in Rust",
            tree.trim(),
        ];
        if let Some(tip) = &tips.queue {
            commit.extend(["-p", tip]);
        }
        let made = self.git(&commit, None, Some(&who)).await?;
        if made.code != Some(0) {
            return Err(Trouble::Git);
        }
        let commit = made.text().trim().to_owned();
        let line = format!("{commit}:refs/heads/{BRANCH}");
        let push = ["push", "--quiet", "--no-verify", &self.address, &line];
        let pushed = self.git(&push, None, None).await;
        if matches!(&pushed, Ok(done) if done.code == Some(0)) {
            return Ok(true);
        }
        // The words of Git differ by language and version. What GitHub has now tells more.
        let now = self.tips().await?.queue;
        if now.as_ref() == Some(&commit) {
            Ok(true)
        } else if now == tips.queue {
            Err(Trouble::Refused)
        } else {
            Ok(false)
        }
    }
}
