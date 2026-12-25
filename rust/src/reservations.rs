//! Who works in which folder. Putting files back, or removing a folder, needs that folder for
//! itself, also what is above and inside it. The start of an agent and a change by Git only wait
//! for that and never for each other. As the reservations of `workspaceLease.ts`.

use crate::paths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::Notify;

struct Held {
    id: u64,
    folder: PathBuf,
    alone: bool,
}

static HELD: Mutex<(u64, Vec<Held>)> = Mutex::new((0, Vec::new()));
static FREED: Notify = Notify::const_new();

/// Gives the folder free again when dropped.
pub struct Reserved(u64);

impl Drop for Reserved {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|held| held.into_inner());
        held.1.retain(|other| other.id != self.0);
        FREED.notify_waiters();
    }
}

fn try_take(folder: &Path, alone: bool) -> Option<Reserved> {
    let mut held = HELD.lock().unwrap_or_else(|held| held.into_inner());
    let taken = held.1.iter().any(|other| {
        (alone || other.alone)
            && (other.folder.starts_with(folder) || folder.starts_with(&other.folder))
    });
    if taken {
        return None;
    }
    held.0 += 1;
    let id = held.0;
    held.1.push(Held {
        id,
        folder: folder.to_owned(),
        alone,
    });
    Some(Reserved(id))
}

async fn take(folder: &Path, alone: bool) -> Reserved {
    let folder = paths::place(folder).unwrap_or_else(|| paths::tidy(folder));
    loop {
        let freed = FREED.notified();
        tokio::pin!(freed);
        freed.as_mut().enable();
        if let Some(reserved) = try_take(&folder, alone) {
            return reserved;
        }
        freed.await;
    }
}

/// For work that rewrites or removes a folder.
pub async fn alone(folder: &Path) -> Reserved {
    take(folder, true).await
}

/// For work that must not meet such work.
pub async fn beside(folder: &Path) -> Reserved {
    take(folder, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn an_agent_waits_while_files_go_back() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        let (tree, inside) = (base.join("tree"), base.join("tree/part"));
        let soon = async |folder: &Path, alone| {
            let taking = take(folder, alone);
            tokio::time::timeout(Duration::from_millis(50), taking).await
        };
        let (first, second) = (beside(&tree).await, beside(&tree).await);
        assert!(soon(&inside, true).await.is_err());
        drop(first);
        assert!(soon(&base, true).await.is_err());
        let waiting = tokio::spawn({
            let tree = tree.clone();
            async move { alone(&tree).await }
        });
        drop(second);
        let going_back = waiting.await.unwrap();
        assert!(soon(&inside, false).await.is_err());
        // One whose name only begins the same is another folder.
        assert!(soon(&base.join("tree-2"), false).await.is_ok());
        drop(going_back);
        assert!(soon(&inside, false).await.is_ok());
    }
}
