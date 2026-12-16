//! End-to-end tests of the write path against real Git repositories.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use scopeboard_core::model::{CardInput, CardPatch, ChangeSource, ConflictResolution, MergeSide, NewProject, Role, WriteOutcome};
use scopeboard_store::config::{Config, GitMode};
use scopeboard_store::ops::Operation;
use scopeboard_store::{Actor, Scopeboard, change};

/// Configuration with a fresh database schema, or `None` without test database.
async fn config(data: &Path, mode: GitMode) -> Option<Config> {
    let Some(url) = scopeboard_store::db::testing::test_database_url() else {
        eprintln!("SCOPEBOARD_TEST_DATABASE_URL nicht gesetzt, Test übersprungen");
        return None;
    };
    let schema = scopeboard_store::db::testing::fresh_schema(&url).await;
    Some(config_with(data, mode, &url, &schema))
}

fn config_with(data: &Path, mode: GitMode, url: &str, schema: &str) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        public_url: None,
        data_dir: data.to_path_buf(),
        database_url: url.to_string(),
        database_schema: Some(schema.to_string()),
        cookie_secure: false,
        session_ttl: Duration::from_secs(3600),
        trust_proxy_headers: false,
        git_mode: mode,
        branch: "main".into(),
        fetch_interval: Duration::from_secs(60),
        committer_name: "Scopeboard Test".into(),
        committer_email: "scopeboard@test".into(),
        webhook_secret: None,
    }
}

async fn actor(service: &Scopeboard, source: ChangeSource) -> Actor {
    if service.db().user_by_name("admin".into()).await.unwrap().is_none() {
        service.create_user(None, "admin", "", "", "ein sicheres Passwort", Role::Admin, "test").await.unwrap();
    }
    let user = service.db().user_by_name("admin".into()).await.unwrap().unwrap().info;
    Actor { user, source }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=Extern", "-c", "user.email=extern@test", "-c", "init.defaultBranch=main"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn new_project() -> Operation {
    Operation::CreateProject {
        project: NewProject {
            name: "Projekt X".into(),
            slug: "x".into(),
            key: "X".into(),
            description: "Testprojekt".into(),
            repos: vec![],
            scope: String::new(),
        },
    }
}

fn card_input(title: &str) -> CardInput {
    CardInput { title: title.into(), status: "todo".into(), ..Default::default() }
}

fn saved_card(outcome: WriteOutcome) -> String {
    match outcome {
        WriteOutcome::Saved { card_id: Some(id), .. } => id,
        other => panic!("expected saved card, got {other:?}"),
    }
}

#[tokio::test]
async fn local_mode_write_merge_and_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(cfg) = config(tmp.path(), GitMode::Local).await else { return };
    let service = Scopeboard::start(cfg.clone(), None).await.unwrap();
    assert!(service.is_ready());
    let web = actor(&service, ChangeSource::Web).await;
    let editor = actor(&service, ChangeSource::Vscode).await;

    assert!(matches!(service.write(&web, new_project()).await.unwrap(), WriteOutcome::Saved { .. }));
    let id = saved_card(
        service.write(&web, Operation::CreateCard { project: "x".into(), input: card_input("Erste Karte") }).await.unwrap(),
    );
    assert_eq!(id, "X-001");
    let base = service.card("x", &id).unwrap();

    // Dashboard moves the card, the editor changes the work state from the same base.
    let moved = service
        .write(
            &web,
            change::patch_card("x", &id, &base.version, CardPatch { status: Some("in_progress".into()), ..Default::default() }),
        )
        .await
        .unwrap();
    assert!(matches!(moved, WriteOutcome::Saved { merged: false, .. }));
    let body = base.body.replace("## Arbeitsstand\n", "## Arbeitsstand\nImport beschrieben.\n");
    let edited = service
        .write(
            &editor,
            change::update_card(
                "x",
                &id,
                &base.version,
                CardInput { title: base.title.clone(), status: base.status.clone(), labels: vec![], body, order: None },
            ),
        )
        .await
        .unwrap();
    assert!(matches!(edited, WriteOutcome::Saved { merged: true, .. }), "{edited:?}");
    let card = service.card("x", &id).unwrap();
    assert_eq!(card.status, "in_progress");
    assert!(card.body.contains("Import beschrieben."));

    // Two different status values from the same base conflict.
    let current = service.card("x", &id).unwrap();
    service
        .write(
            &web,
            change::patch_card("x", &id, &current.version, CardPatch { status: Some("review".into()), ..Default::default() }),
        )
        .await
        .unwrap();
    let outcome = service
        .write(
            &editor,
            change::patch_card("x", &id, &current.version, CardPatch { status: Some("done".into()), ..Default::default() }),
        )
        .await
        .unwrap();
    let WriteOutcome::Conflict { draft_id, conflicts, .. } = outcome else { panic!("expected conflict, got {outcome:?}") };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].field, "status");
    assert_eq!(service.card("x", &id).unwrap().status, "review");
    assert_eq!(service.drafts(Some("x")).await.unwrap().len(), 1);

    let resolved = service
        .retry_draft(&editor.user, draft_id, vec![ConflictResolution { field: "status".into(), side: MergeSide::Ours }])
        .await
        .unwrap();
    assert!(matches!(resolved, WriteOutcome::Saved { .. }), "{resolved:?}");
    assert_eq!(service.card("x", &id).unwrap().status, "done");
    assert!(service.drafts(Some("x")).await.unwrap().is_empty());

    // History records author and source.
    let history = service.card_history("x", &id).await.unwrap();
    assert_eq!(history.len(), 5);
    assert_eq!(history[0].commit.source, Some(ChangeSource::Vscode));
    assert!(history.iter().all(|r| r.version.is_some()));
    let first = history.last().unwrap();
    let old = service.card_version("x", &id, first.version.as_deref().unwrap()).await.unwrap();
    assert_eq!(old.status, "todo");

    // Restoring the first version keeps the card id and reaches the shared branch.
    let current = service.card("x", &id).unwrap();
    let restored = service
        .write(
            &web,
            Operation::RestoreCard {
                project: "x".into(),
                card: id.clone(),
                base_version: current.version.clone(),
                from_version: first.version.clone().unwrap(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(restored, WriteOutcome::Saved { .. }));
    assert_eq!(service.card("x", &id).unwrap().status, "todo");

    // Viewers cannot write.
    let mut viewer = web.clone();
    viewer.user.role = Role::Viewer;
    assert!(service.write(&viewer, Operation::CreateCard { project: "x".into(), input: card_input("nein") }).await.is_err());

    // A restart reads the same state.
    drop(service);
    let again = Scopeboard::start(cfg, None).await.unwrap();
    assert_eq!(again.board("x").unwrap().cards.len(), 1);
    let context = again.context("x").unwrap();
    assert!(context.markdown.contains("X-001 · Erste Karte"));
}

struct RemoteSetup {
    _tmp: tempfile::TempDir,
    remote: std::path::PathBuf,
    a: Arc<Scopeboard>,
    b: Arc<Scopeboard>,
    a_dir: std::path::PathBuf,
    a_config: Config,
}

async fn remote_setup() -> Option<RemoteSetup> {
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--quiet"]);
    let mode = GitMode::Remote { url: remote.to_string_lossy().into_owned(), username: None, token: None };
    let a_dir = tmp.path().join("a");
    let a_config = config(&a_dir, mode.clone()).await?;
    let a = Scopeboard::start(a_config.clone(), None).await.unwrap();
    assert!(a.is_ready(), "{:?}", a.not_ready_reason());
    let b = Scopeboard::start(config(&tmp.path().join("b"), mode).await?, None).await.unwrap();
    assert!(b.is_ready());
    Some(RemoteSetup { _tmp: tmp, remote, a, b, a_dir, a_config })
}

#[tokio::test]
async fn remote_mode_concurrent_writers() {
    let Some(setup) = remote_setup().await else { return };
    let (a, b) = (&setup.a, &setup.b);
    let web = actor(a, ChangeSource::Web).await;
    let api = actor(b, ChangeSource::Api).await;

    a.write(&web, new_project()).await.unwrap();
    // B has not fetched yet but the write path fetches before applying.
    let first =
        saved_card(b.write(&api, Operation::CreateCard { project: "x".into(), input: card_input("Von B") }).await.unwrap());
    let second =
        saved_card(a.write(&web, Operation::CreateCard { project: "x".into(), input: card_input("Von A") }).await.unwrap());
    assert_eq!((first.as_str(), second.as_str()), ("X-001", "X-002"));

    // A works on a stale base while B changes another section of the same card.
    let base = a.card("x", &first).unwrap();
    let theirs_body = base.body.replace("## Nächster Schritt\n", "## Nächster Schritt\nPush festlegen.\n");
    b.write(
        &api,
        change::update_card(
            "x",
            &first,
            &base.version,
            CardInput { title: base.title.clone(), status: base.status.clone(), labels: vec![], body: theirs_body, order: None },
        ),
    )
    .await
    .unwrap();
    let outcome = a
        .write(
            &web,
            change::patch_card(
                "x",
                &first,
                &base.version,
                CardPatch { status: Some("in_progress".into()), ..Default::default() },
            ),
        )
        .await
        .unwrap();
    assert!(matches!(outcome, WriteOutcome::Saved { merged: true, .. }), "{outcome:?}");

    // An external commit arrives through the remote.
    let ext = setup._tmp.path().join("extern");
    git(setup._tmp.path(), &["clone", "--quiet", setup.remote.to_str().unwrap(), ext.to_str().unwrap()]);
    let card_file = ext.join("projekte/x/tasks/X-002.md");
    let text = std::fs::read_to_string(&card_file).unwrap().replace("status: todo", "status: review");
    std::fs::write(&card_file, text).unwrap();
    git(&ext, &["commit", "--quiet", "-am", "Extern verschoben"]);
    git(&ext, &["push", "--quiet", "origin", "main"]);
    let mut events = b.subscribe();
    b.sync_once().await;
    assert_eq!(b.card("x", "X-002").unwrap().status, "review");
    assert!(events.try_recv().is_ok());

    // Both instances end on the same commit containing all changes.
    a.sync_once().await;
    let card = a.card("x", &first).unwrap();
    assert_eq!(card.status, "in_progress");
    assert!(card.body.contains("Push festlegen."));
    assert_eq!(a.board("x").unwrap().head, b.board("x").unwrap().head);
    let log = git(&ext, &["log", "--format=%an|%s", "origin/main"]);
    assert!(log.contains("Karte X-001"), "{log}");
}

#[tokio::test]
async fn remote_unavailable_keeps_draft() {
    let Some(setup) = remote_setup().await else { return };
    let a = &setup.a;
    let web = actor(a, ChangeSource::Web).await;
    a.write(&web, new_project()).await.unwrap();
    let head_before = a.board("x").unwrap().head;

    let moved = setup.remote.with_extension("offline");
    std::fs::rename(&setup.remote, &moved).unwrap();
    let outcome = a.write(&web, Operation::CreateCard { project: "x".into(), input: card_input("Offline") }).await.unwrap();
    assert!(matches!(outcome, WriteOutcome::Pending { .. }), "{outcome:?}");
    // The confirmed state stays visible.
    assert_eq!(a.board("x").unwrap().head, head_before);
    assert!(a.board("x").unwrap().cards.is_empty());
    let status = a.storage_status().await;
    assert_eq!(status.pending_drafts, 1);
    assert!(status.last_error.is_some());

    std::fs::rename(&moved, &setup.remote).unwrap();
    a.sync_once().await;
    assert_eq!(a.board("x").unwrap().cards.len(), 1);
    assert_eq!(a.storage_status().await.pending_drafts, 0);
    assert!(a.storage_status().await.last_error.is_none());

    // A clone that exists keeps serving after a restart without the remote.
    std::fs::rename(&setup.remote, &moved).unwrap();
    assert!(setup.a_dir.join("repo/.git").is_dir());
    let restarted = Scopeboard::start(setup.a_config.clone(), None).await.unwrap();
    assert!(restarted.is_ready());
    assert_eq!(restarted.board("x").unwrap().cards.len(), 1);
}

/// A repository started in local mode keeps its history when switched to remote mode.
#[tokio::test]
async fn switch_from_local_to_remote_keeps_history() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let Some(local_cfg) = config(&data, GitMode::Local).await else { return };
    let local = Scopeboard::start(local_cfg.clone(), None).await.unwrap();
    let web = actor(&local, ChangeSource::Web).await;
    assert!(matches!(local.write(&web, new_project()).await.unwrap(), WriteOutcome::Saved { .. }));
    let id = saved_card(
        local.write(&web, Operation::CreateCard { project: "x".into(), input: card_input("Lokal angelegt") }).await.unwrap(),
    );
    drop(local);

    // A remote with unrelated history is refused, nothing local is lost.
    let foreign = tmp.path().join("foreign.git");
    std::fs::create_dir_all(&foreign).unwrap();
    git(&foreign, &["init", "--bare", "--quiet"]);
    let seed = tmp.path().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet"]);
    std::fs::write(seed.join("README.md"), "fremd\n").unwrap();
    git(&seed, &["add", "README.md"]);
    git(&seed, &["commit", "--quiet", "-m", "fremd"]);
    git(&seed, &["push", "--quiet", foreign.to_str().unwrap(), "HEAD:refs/heads/main"]);
    let mut cfg = local_cfg.clone();
    cfg.git_mode = GitMode::Remote { url: foreign.to_string_lossy().into_owned(), username: None, token: None };
    let refused = Scopeboard::start(cfg, None).await;
    let still_local = match refused {
        Ok(service) => {
            assert!(!service.is_ready());
            assert!(service.not_ready_reason().unwrap_or_default().contains("Historie"), "{:?}", service.not_ready_reason());
            drop(service);
            true
        }
        Err(err) => {
            assert!(err.to_string().contains("Historie"), "{err}");
            true
        }
    };
    assert!(still_local);

    // An empty remote receives the local history.
    let remote = tmp.path().join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--quiet"]);
    let mut cfg = local_cfg;
    cfg.git_mode = GitMode::Remote { url: remote.to_string_lossy().into_owned(), username: None, token: None };
    let service = Scopeboard::start(cfg, None).await.unwrap();
    assert!(service.is_ready(), "{:?}", service.not_ready_reason());
    assert_eq!(service.card("x", &id).unwrap().title, "Lokal angelegt");
    let files = git(&remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(files.contains(&format!("projekte/x/tasks/{id}.md")), "{files}");
}
