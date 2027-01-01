use super::*;

struct Lab {
    base: PathBuf,
    pages: pages::Pages,
}

impl Lab {
    fn new() -> Self {
        let base = std::env::temp_dir().join(crate::time::uuid());
        for folder in [
            "project/web/img",
            "data/secrets",
            "data/attachments",
            "else",
        ] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        for file in [
            "project/a.png",
            "project/a.rs",
            "project/web/index.html",
            "project/web/img/b.svg",
            "project/web/.hidden.css",
            "project/top.css",
            "data/secrets/key.png",
            "data/statev2.sqlite.db",
            "else/c.png",
            "else/c.rs",
        ] {
            std::fs::write(base.join(file), file).unwrap();
        }
        let base = real(&base).unwrap();
        Lab {
            base,
            pages: pages::Pages::default(),
        }
    }

    fn ask(&self, resource: Value) -> Result<Claim, String> {
        let kind = kind_of(&resource).to_owned();
        let root = text(&self.base.join("project"));
        let grant = Grant {
            data_dir: &self.base.join("data"),
            resource: &resource,
            root: &root,
            pages: &self.pages,
        };
        let answer = grant.any(&kind, None, None);
        answer
            .map(|granted| granted.claim)
            .map_err(|error| error["error"]["_tag"].as_str().unwrap_or("Die").to_owned())
    }

    fn file(&self, kind: &str, path: &str) -> Result<Claim, String> {
        let path = path.replace("BASE", &text(&self.base));
        self.ask(json!({ "_tag": kind, "path": path, "cwd": "" }))
    }

    fn load(&self, claim: &Claim, name: &str) -> bool {
        resolve(&self.base.join("data"), &self.pages, claim.clone(), name).is_some()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn only_a_right_signature_opens_an_address() {
    let signer = Signer(vec![1; 32]);
    let claims = |expires_at| Claims {
        version: 1,
        claim: Claim::ProjectFavicon {
            workspace_root: "/a".into(),
            relative_path: None,
        },
        expires_at,
    };
    let token = signer.sign(&claims(now_ms() + 1000)).unwrap();
    assert!(signer.open::<Claims>(&token).is_some());
    assert!(
        signer
            .open::<Claims>(&signer.sign(&claims(now_ms() - 1)).unwrap())
            .is_none()
    );
    assert!(Signer(vec![2; 32]).open::<Claims>(&token).is_none());
    let (payload, tag) = token.split_once('.').unwrap();
    let changed = URL_SAFE_NO_PAD.encode(
        String::from_utf8(URL_SAFE_NO_PAD.decode(payload).unwrap())
            .unwrap()
            .replace("/a", "/b"),
    );
    for wrong in [
        format!("{changed}.{tag}"),
        format!("{payload}."),
        payload.to_owned(),
        format!("{token}.x"),
        format!("{token}="),
        String::new(),
    ] {
        assert!(signer.open::<Claims>(&wrong).is_none());
    }
}

#[test]
fn shows_files_of_the_project_and_not_the_servers_own() {
    let lab = Lab::new();
    for kind in ["workspace-file", "draft-workspace-file"] {
        assert!(lab.file(kind, "a.png").is_ok());
        assert!(lab.file(kind, "BASE/project/web/../a.png").is_ok());
        let wrong_type = Err("AssetPreviewTypeValidationError".to_owned());
        assert_eq!(lab.file(kind, "a.rs"), wrong_type);
        for outside in ["../else/c.png", "web/../../else/c.png", "..", ""] {
            assert_eq!(
                lab.file(kind, outside),
                Err("AssetWorkspacePathValidationError".into())
            );
        }
        assert_eq!(
            lab.file(kind, "gone.png"),
            Err("AssetWorkspaceAssetNotFoundError".into())
        );
    }
    // A file named in full may be anywhere, but never be one of the server's own.
    for (path, there) in [
        ("BASE/else/c.png", true),
        ("a.png", true),
        ("BASE/data/secrets/key.png", false),
        ("../data/secrets/key.png", false),
        ("BASE/data/statev2.sqlite.db", false),
        ("BASE/else/../data/secrets/key.png", false),
        ("//pc/share/c.png", false),
        (r"\\pc\share\c.png", false),
        ("BASE/project", false),
    ] {
        assert_eq!(lab.file("media-file", path).is_ok(), there, "{path}");
    }
    let download = |path: &str| {
        let path = format!("{}/{path}", text(&lab.base));
        lab.ask(json!({ "_tag": "media-file", "path": path, "disposition": "attachment" }))
    };
    assert!(download("else/c.rs").is_ok());
    assert!(download("data/secrets/key.png").is_err());
}

#[test]
fn a_file_always_needs_the_permission_for_files() {
    let lab = Lab::new();
    let path = text(&lab.base.join("else/c.png"));
    for kind in ["workspace-file", "draft-workspace-file"] {
        for tag in [
            kind.to_owned(),
            format!("{kind} "),
            format!("\t{kind}"),
            kind.to_uppercase(),
        ] {
            let resource = json!({ "_tag": tag, "path": path, "disposition": "attachment" });
            let shown = lab.ask(resource.clone()).is_ok();
            assert!(
                !shown || scope_of(&resource) == "filesystem:read",
                "{tag:?}"
            );
        }
    }
    let media = json!({ "_tag": "media-file", "path": path, "disposition": "inline" });
    assert_eq!(scope_of(&media), "orchestration:read");
}

#[test]
fn a_page_loads_only_what_is_beside_and_below_it() {
    let lab = Lab::new();
    let page = lab.file("workspace-file", "web/index.html").unwrap();
    assert!(lab.load(&page, "index.html") && lab.load(&page, "img/b.svg"));
    for closed in [
        "../a.png",
        "../top.css",
        ".hidden.css",
        "img/../../a.png",
        "/etc/passwd",
        "img",
        "",
    ] {
        assert!(!lab.load(&page, closed), "{closed}");
    }
    let one = lab.file("workspace-file", "a.png").unwrap();
    assert!(lab.load(&one, "a.png") && !lab.load(&one, "a.rs"));

    let root = text(&lab.base.join("project"));
    let first = lab.pages.revision(&root, "web/index.html");
    assert_eq!(first, lab.pages.revision(&root, "web/index.html"));
    // Nor is a file outside the project looked at, whatever the page asks for.
    let outside = lab.base.join("else/c.png");
    for named in [text(&outside), "web/../../else/c.png".into()] {
        lab.pages.asked(&root, "web/index.html", &named);
    }
    std::fs::write(&outside, "changed").unwrap();
    std::fs::write(lab.base.join("project/a.png"), "elsewhere").unwrap();
    assert_eq!(first, lab.pages.revision(&root, "web/index.html"));
    std::fs::write(
        lab.base.join("project/web/img/b.svg"),
        "a file it asked for",
    )
    .unwrap();
    assert_ne!(first, lab.pages.revision(&root, "web/index.html"));
}

#[cfg(unix)]
#[test]
fn a_changed_link_opens_nothing_else() {
    let lab = Lab::new();
    let project = lab.base.join("project");
    let link = |to: &str, name: &str| {
        let _ = std::fs::remove_file(project.join(name));
        std::os::unix::fs::symlink(lab.base.join(to), project.join(name)).unwrap();
    };
    link("project/a.png", "l.png");
    let claim = lab.file("workspace-file", "l.png").unwrap();
    assert!(lab.load(&claim, "l.png"));
    for to in ["data/secrets/key.png", "else/c.png", "project/a.rs"] {
        link(to, "l.png");
        assert!(!lab.load(&claim, "l.png"), "{to}");
    }
    // A link out of the project gives an address for that one file.
    link("else/c.png", "l.png");
    let claim = lab.file("workspace-file", "l.png").unwrap();
    assert!(matches!(claim, Claim::MediaFileExact { .. }) && lab.load(&claim, "c.png"));
    link("data/secrets/key.png", "l.png");
    assert!(lab.file("workspace-file", "l.png").is_err());
    // Another file with the same name is not the one that was allowed.
    std::fs::rename(lab.base.join("else/c.rs"), lab.base.join("else/c.png")).unwrap();
    assert!(!lab.load(&claim, "c.png"));
    // Nor is a link inside a page's folder that leads out of it.
    link("project/a.png", "web/out.png");
    link("data/secrets/key.png", "web/key.png");
    let page = lab.file("workspace-file", "web/index.html").unwrap();
    assert!(!lab.load(&page, "out.png") && !lab.load(&page, "key.png"));
}

#[test]
fn finds_plain_pictures_in_what_a_tool_gave_back() {
    let output = json!({ "content": [
        { "type": "text", "text": "x" },
        { "type": "image", "mimeType": "image/svg+xml", "data": "PHN2Zz4=" },
        { "type": "image", "mimeType": "image/PNG", "data": "YQ==" },
        { "type": "image", "source": { "type": "url", "media_type": "image/png", "url": "http://x" } },
        { "type": "image", "source": { "type": "base64", "media_type": "image/webp", "data": "Yg==" } },
    ] });
    let found = pictures(&output);
    assert_eq!(
        found,
        [
            ("image/png".into(), b"a".to_vec()),
            ("image/webp".into(), b"b".to_vec())
        ]
    );
    assert!(pictures(&json!("text")).is_empty());
    let read = json!({ "type": "image", "file": { "type": "image/png", "base64": "AAAA" } });
    assert_eq!(pictures(&read), [("image/png".to_owned(), vec![0; 3])]);
}
