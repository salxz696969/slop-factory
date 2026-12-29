use super::api::{
    ForgeClient, encode_component, normalize_gitea_pr, normalize_github_pr, normalize_gitlab_mr,
    resolve_api_base,
};
use super::board::{apply_board_action, column_for_issue, load_board};
use super::remote::{ForgeKind, parse_remote_url};
use super::store::{HostConfig, load_host, load_local_board, save_host};
use serde_json::json;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("slop-forge-test-{name}-{}", crate::time::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parses_https_ssh_scp_and_self_hosted_remote_urls() {
    let gh = parse_remote_url("origin", "https://github.com/salxz696969/slop-factory.git").unwrap();
    assert_eq!(gh.host, "github.com");
    assert_eq!(gh.owner, "salxz696969");
    assert_eq!(gh.repo, "slop-factory");
    assert_eq!(gh.detected_kind, ForgeKind::Github);
    assert_eq!(gh.web_url, "https://github.com/salxz696969/slop-factory");

    let scp = parse_remote_url("origin", "git@gitlab.company.local:team/platform/api.git").unwrap();
    assert_eq!(scp.host, "gitlab.company.local");
    assert_eq!(scp.owner, "team/platform");
    assert_eq!(scp.repo, "api");
    assert_eq!(scp.path, "team/platform/api");
    assert_eq!(scp.detected_kind, ForgeKind::Gitlab);
    assert_eq!(
        scp.web_url,
        "https://gitlab.company.local/team/platform/api"
    );

    let gitea =
        parse_remote_url("origin", "http://user:secret@git.internal:3000/org/app.git").unwrap();
    assert_eq!(gitea.host, "git.internal");
    assert_eq!(gitea.port, Some(3000));
    assert_eq!(gitea.web_url, "http://git.internal:3000/org/app");
    assert!(!gitea.url.contains("secret"));
    assert_eq!(gitea.detected_kind, ForgeKind::Plain);

    let ssh_port =
        parse_remote_url("origin", "ssh://git@gitea.office.lan:2222/dev/tool.git").unwrap();
    assert_eq!(ssh_port.host, "gitea.office.lan");
    assert_eq!(ssh_port.detected_kind, ForgeKind::Gitea);
    assert_eq!(ssh_port.web_url, "https://gitea.office.lan/dev/tool");

    // Local Windows or POSIX paths must not be treated as remote URLs.
    assert!(parse_remote_url("origin", r"C:\Users\dev\repo").is_none());
    assert!(parse_remote_url("origin", "/tmp/bare.git").is_none());
}

#[test]
fn resolves_api_bases_for_cloud_and_self_hosted() {
    let gh = parse_remote_url("origin", "https://github.com/a/b.git").unwrap();
    assert_eq!(
        resolve_api_base(&gh, ForgeKind::Github, ""),
        "https://api.github.com"
    );

    let ghe = parse_remote_url("origin", "https://git.corp.local/a/b.git").unwrap();
    assert_eq!(
        resolve_api_base(&ghe, ForgeKind::Github, ""),
        "https://git.corp.local/api/v3"
    );
    assert_eq!(
        resolve_api_base(&ghe, ForgeKind::Gitlab, ""),
        "https://git.corp.local/api/v4"
    );
    assert_eq!(
        resolve_api_base(&ghe, ForgeKind::Gitea, ""),
        "https://git.corp.local/api/v1"
    );
    assert_eq!(
        resolve_api_base(&ghe, ForgeKind::Gitea, "https://git.corp.local/sub/api/v1/"),
        "https://git.corp.local/sub/api/v1"
    );
}

#[test]
fn encodes_nested_gitlab_project_paths() {
    assert_eq!(encode_component("group/sub/repo"), "group%2Fsub%2Frepo");
}

#[test]
fn saves_and_reloads_host_config_including_token_and_tls_toggle() {
    let dir = temp_dir("host");
    let saved = save_host(
        &dir,
        "git.company.local",
        Some(ForgeKind::Gitlab),
        Some("glpat-secret".into()),
        false,
        Some("https://git.company.local/api/v4/".into()),
        Some(true),
    )
    .unwrap();
    assert_eq!(saved.kind, Some(ForgeKind::Gitlab));
    assert_eq!(saved.token, "glpat-secret");
    assert_eq!(saved.api_base, "https://git.company.local/api/v4");
    assert!(saved.insecure_tls);

    let loaded = load_host(&dir, "GIT.COMPANY.LOCAL");
    assert_eq!(loaded.token, "glpat-secret");
    assert!(loaded.insecure_tls);

    let cleared = save_host(&dir, "git.company.local", None, None, true, None, None).unwrap();
    assert!(cleared.token.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn maps_issue_labels_to_kanban_columns() {
    assert_eq!(column_for_issue("open", &[]), "backlog");
    assert_eq!(column_for_issue("open", &["status:todo".into()]), "todo");
    assert_eq!(
        column_for_issue("open", &["in-progress".into()]),
        "in-progress"
    );
    assert_eq!(
        column_for_issue("open", &["status:review".into()]),
        "review"
    );
    assert_eq!(column_for_issue("closed", &["status:todo".into()]), "done");
}

#[test]
fn local_kanban_board_creates_moves_and_deletes_cards_and_columns() {
    let dir = temp_dir("board");
    let remote = parse_remote_url("origin", "https://git.company.local/team/app.git").unwrap();
    let client = ForgeClient::new(remote, &HostConfig::default());
    let key = "git.company.local/team/app";

    let initial = load_board(&client, &dir, key, Some("local"));
    assert_eq!(initial["active"]["source"], "local");
    assert_eq!(initial["active"]["columns"].as_array().unwrap().len(), 5);

    let after_create = apply_board_action(
        &client,
        &dir,
        key,
        &json!({
            "source": "local",
            "op": "createCard",
            "columnId": "todo",
            "title": "Build Kanban board",
            "body": "Support moving cards",
        }),
    )
    .unwrap();
    let todo_cards = after_create["columns"][1]["cards"].as_array().unwrap();
    assert_eq!(todo_cards.len(), 1);
    let card_id = todo_cards[0]["id"].as_str().unwrap().to_owned();

    let after_move = apply_board_action(
        &client,
        &dir,
        key,
        &json!({
            "source": "local",
            "op": "moveCard",
            "cardId": card_id,
            "toColumn": "in-progress",
        }),
    )
    .unwrap();
    assert_eq!(
        after_move["columns"][1]["cards"].as_array().unwrap().len(),
        0
    );
    assert_eq!(
        after_move["columns"][2]["cards"].as_array().unwrap().len(),
        1
    );

    let after_col = apply_board_action(
        &client,
        &dir,
        key,
        &json!({ "source": "local", "op": "addColumn", "name": "QA Testing" }),
    )
    .unwrap();
    assert_eq!(after_col["columns"].as_array().unwrap().len(), 6);
    assert_eq!(after_col["columns"][5]["id"], "qa-testing");

    let persisted = load_local_board(&dir, key);
    assert_eq!(persisted.columns.len(), 6);
    assert_eq!(persisted.columns[2].cards[0].title, "Build Kanban board");

    let after_delete = apply_board_action(
        &client,
        &dir,
        key,
        &json!({ "source": "local", "op": "deleteCard", "cardId": card_id }),
    )
    .unwrap();
    assert_eq!(
        after_delete["columns"][2]["cards"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn normalizes_prs_across_github_gitlab_and_gitea() {
    let gh = normalize_github_pr(&json!({
        "number": 12,
        "title": "Add board",
        "state": "open",
        "draft": true,
        "user": { "login": "alice" },
        "head": { "ref": "feat/board" },
        "base": { "ref": "main" },
        "html_url": "https://github.com/a/b/pull/12",
        "labels": [{ "name": "ui" }],
    }));
    assert_eq!(gh["number"], 12);
    assert_eq!(gh["draft"], true);
    assert_eq!(gh["sourceBranch"], "feat/board");

    let gl = normalize_gitlab_mr(&json!({
        "iid": 7,
        "title": "Draft: Fix CI",
        "state": "opened",
        "author": { "username": "bob" },
        "source_branch": "fix/ci",
        "target_branch": "main",
        "web_url": "https://gitlab.local/g/p/-/merge_requests/7",
        "labels": ["ci"],
    }));
    assert_eq!(gl["number"], 7);
    assert_eq!(gl["state"], "open");
    assert_eq!(gl["draft"], true);

    let gt = normalize_gitea_pr(&json!({
        "number": 3,
        "title": "Update docs",
        "state": "open",
        "user": { "login": "carol" },
        "head": { "ref": "docs" },
        "base": { "ref": "main" },
        "html_url": "https://git.local/o/r/pulls/3",
        "labels": [],
    }));
    assert_eq!(gt["number"], 3);
    assert_eq!(gt["author"], "carol");
}
