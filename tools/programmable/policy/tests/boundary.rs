use bay_scope::*;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn path(name: &str) -> DocPath {
    DocPath::try_from(name.to_owned()).unwrap()
}

struct Session {
    who: Principal,
    target: Target,
    policy: Pin,
    limits: Limits,
    task: Limits,
    now: u64,
    connected: bool,
}

impl Session {
    fn new(subject: u128) -> Self {
        let limits = Limits {
            operations: [Operation::Read, Operation::Edit, Operation::Delegate].into(),
            paths: [path("src/main.js"), path("tests/basic.json")].into(),
            max_bytes: 4096,
            max_seconds: 10,
            expires_at: 100,
        };
        Self {
            who: Principal { issuer: id(90), subject: id(subject), role: Role::Author },
            target: Target {
                audience: id(80),
                workspace: id(70),
                revision: Pin::digest(b"draft"),
                age: Age::Current,
                route: Route::Provider(id(60)),
            },
            policy: Pin::digest(b"policy"),
            task: limits.clone(),
            limits,
            now: 1,
            connected: true,
        }
    }

    fn grant(&self, n: u128) -> Grant {
        Grant {
            id: id(n),
            subject: self.who,
            target: self.target.clone(),
            policy: self.policy.clone(),
            limits: self.limits.clone(),
        }
    }

    fn edit(&self, n: u128) -> Request {
        Request {
            grant: id(n),
            target: self.target.clone(),
            path: path("src/main.js"),
            operation: Operation::Edit,
            bytes: 4,
            input: Pin::digest(b"edit"),
        }
    }
}

impl VerifiedCaller for Session {
    fn principal(&self) -> Principal { self.who }
    fn audience(&self) -> Uuid { self.target.audience }
    fn now(&self) -> u64 { self.now }
    fn authority(&self, _: &Target) -> Option<Authority<'_>> {
        Some(Authority {
            target: &self.target,
            policy: &self.policy,
            host: &self.limits,
            workspace: &self.limits,
            caller: &self.limits,
            task: &self.task,
            provider: self.connected.then_some(&self.limits),
        })
    }
}

impl RootIssuer for Session {}

fn document(user: &Session, text: &str) -> search::Document {
    search::Document {
        target: user.target.clone(),
        path: path("src/main.js"),
        size: text.len() as u64,
        digest: Pin::digest(text.as_bytes()),
    }
}

fn absent(binding: &withdrawal::Binding) -> withdrawal::Confirmation {
    withdrawal::Confirmation {
        binding: withdrawal::Binding {
            id: binding.id,
            subject: binding.subject,
            target: binding.target.clone(),
            policy: binding.policy.clone(),
        },
        evidence: Pin::digest(binding.id.as_bytes()),
    }
}

#[test]
fn bounded_search_reports_byte_ranges_not_symbol_identity() {
    use search::Method::{Exact, Token};
    let user = Session::new(1);
    let mut grants = Grants::default();
    grants.issue(&user, user.grant(10)).unwrap();
    let text = "αfoo foo foo_bar food";
    let scan = |method| grants.search(&user, id(10), document(&user, text), method, "foo")
        .unwrap().scan(text).unwrap().release(&grants, &user).unwrap();
    assert_eq!(scan(Exact).ranges, [2..5, 6..9, 10..13, 18..21]);
    let result = scan(Token);
    assert_eq!(result.ranges, vec![6..9]);
    assert_eq!(result.path, path("src/main.js"));
    assert_eq!(result.target, user.target);
    assert_eq!(result.digest, Pin::digest(text.as_bytes()));
    assert!(!result.truncated);
    let many = "foo ".repeat(129);
    let partial = grants.search(&user, id(10), document(&user, &many), Token, "foo")
        .unwrap().scan(&many).unwrap().release(&grants, &user).unwrap();
    assert!(partial.truncated);
    assert_eq!(partial.ranges.last(), Some(&(508..511)));
}

#[test]
fn javascript_structure_excludes_comments_strings_and_member_calls() {
    use search::Method::{JsCall, JsFunction, Token};
    let user = Session::new(1);
    let mut grants = Grants::default();
    grants.issue(&user, user.grant(10)).unwrap();
    let text = "// π run()\nfunction run(){obj.run(); run('run');} run`tag`;";
    let scan = |method| grants.search(&user, id(10), document(&user, text), method, "run")
        .unwrap().scan(text).unwrap().release(&grants, &user).unwrap();
    let lexical = scan(Token);
    assert_eq!(lexical.ranges.len(), 6);
    assert_eq!(scan(JsFunction).ranges, lexical.ranges[1..2]);
    assert_eq!(scan(JsCall).ranges, lexical.ranges[3..4]);
    let broken = "function run( {";
    let invalid = grants.search(&user, id(10), document(&user, broken), JsFunction, "run").unwrap();
    assert!(matches!(invalid.scan(broken), Err(Error::Invalid)));
    let many = "run();".repeat(129);
    let pending = grants.search(&user, id(10), document(&user, &many), JsCall, "run")
        .unwrap().scan(&many).unwrap();
    grants.withdraw(&user, id(10)).unwrap();
    assert!(matches!(pending.release(&grants, &user), Err(Error::Revoked)));
}

#[test]
fn stale_or_withdrawn_search_does_not_release_even_empty_results() {
    use search::Method::Exact;
    let owner = Session::new(1);
    let mut user = Session::new(2);
    let mut grants = Grants::default();
    grants.issue(&owner, owner.grant(10)).unwrap();
    grants.delegate(&owner, id(10), user.grant(11)).unwrap();
    let query = |u: &Session| grants.search(u, id(11), document(u, "text"), Exact, "absent").unwrap();
    assert!(matches!(query(&user).scan("edit"), Err(Error::Stale)));
    let pending = query(&user).scan("text").unwrap();
    user.connected = false;
    assert!(matches!(pending.release(&grants, &user), Err(Error::Unavailable)));
    user.connected = true;
    let pending = query(&user).scan("text").unwrap();
    let saved = user.target.revision.clone();
    user.target.revision = Pin::digest(b"new");
    assert!(matches!(pending.release(&grants, &user), Err(Error::Stale)));
    user.target.revision = saved;
    let pending = query(&user).scan("text").unwrap();
    grants.withdraw(&owner, id(10)).unwrap();
    assert!(matches!(pending.release(&grants, &user), Err(Error::Revoked)));
}

#[test]
fn historical_search_needs_its_own_revision_and_read_grant() {
    use search::Method::Token;
    let mut user = Session::new(1);
    let mut grants = Grants::default();
    grants.issue(&user, user.grant(10)).unwrap();
    user.target.age = Age::Historical;
    grants.issue(&user, user.grant(11)).unwrap();
    for grant in [10, 11] {
        assert!(matches!(grants.search(&user, id(grant), document(&user, "old"), Token, "old"), Err(Error::Denied)));
    }
    user.task.operations.insert(Operation::ReadHistory);
    user.limits.operations.insert(Operation::ReadHistory);
    grants.issue(&user, user.grant(12)).unwrap();
    let mut denied = document(&user, "old");
    denied.path = path("private");
    assert!(matches!(grants.search(&user, id(12), denied, Token, "old"), Err(Error::Denied)));
    let selected = grants.search(&user, id(12), document(&user, "old"), Token, "old")
        .unwrap().scan("old").unwrap().release(&grants, &user).unwrap();
    assert_eq!(selected.target.age, Age::Historical);
    assert_eq!(selected.ranges.first(), Some(&(0..3)));
}

#[test]
fn revoked_parent_blocks_in_flight_child_not_independent_grant() {
    let (owner, parent, child) = (Session::new(1), Session::new(2), Session::new(3));
    let mut grants = Grants::default();
    grants.issue(&owner, parent.grant(10)).unwrap();
    let mut narrow = child.grant(11);
    narrow.limits.operations = [Operation::Edit].into();
    narrow.limits.paths = [path("src/main.js")].into();
    grants.delegate(&parent, id(10), narrow).unwrap();
    grants.issue(&owner, child.grant(12)).unwrap();
    assert!(matches!(grants.delegate(&child, id(11), child.grant(13)), Err(Error::Denied)));
    let mut test = child.edit(11);
    test.path = path("tests/basic.json");
    assert!(matches!(grants.prepare(&child, test), Err(Error::Denied)));
    let review = grants.prepare(&child, child.edit(11)).unwrap();
    grants.withdraw(&owner, id(10)).unwrap();
    assert!(matches!(grants.with_recheck(&child, review, |_| panic!()), Err(Error::Revoked)));
    let independent = grants.prepare(&child, child.edit(12)).unwrap();
    let digest = grants.with_recheck(&child, independent, |r| r.input.clone()).unwrap();
    assert_eq!(digest, Pin::digest(b"edit"));
}

#[test]
fn withdrawal_distinguishes_local_pending_and_confirmed_per_descendant() {
    use withdrawal::{Confirmation, Provider, State};
    struct Directory {
        identity: Uuid,
        bindings: std::collections::BTreeSet<Uuid>,
        calls: Vec<Uuid>,
        lost_reply: bool,
    }
    impl Provider for Directory {
        fn identity(&self) -> Uuid { self.identity }
        fn withdraw_and_verify(&mut self, grant: &withdrawal::Binding) -> Option<Confirmation> {
            self.calls.push(grant.id);
            self.bindings.remove(&grant.id);
            if self.lost_reply && grant.id == id(7) {
                return None;
            }
            let mut proof = absent(grant);
            if self.lost_reply && grant.id == id(8) {
                proof.binding.target.workspace = id(900);
            }
            Some(proof)
        }
    }
    let (mut owner, child, leaf) = (Session::new(1), Session::new(2), Session::new(3));
    let mut grants = Grants::default();
    grants.issue(&owner, child.grant(10)).unwrap();
    grants.delegate(&child, id(10), leaf.grant(7)).unwrap();
    grants.delegate(&leaf, id(7), leaf.grant(8)).unwrap();
    grants.issue(&owner, leaf.grant(20)).unwrap();
    let mut provider = Directory {
        identity: id(60),
        bindings: [id(10), id(7), id(8), id(20)].into(),
        calls: vec![],
        lost_reply: true,
    };
    assert!(matches!(grants.reconcile(&owner, id(10), &mut provider), Err(Error::Denied)));
    assert!(matches!(grants.withdraw(&leaf, id(10)), Err(Error::Denied)));
    let review = grants.prepare(&leaf, leaf.edit(8)).unwrap();
    owner.connected = false;
    let local = grants.withdraw(&owner, id(10)).unwrap();
    assert_eq!(local, [(id(7), State::Pending), (id(8), State::Pending), (id(10), State::Pending)].into());
    assert!(matches!(grants.with_recheck(&leaf, review, |_| panic!()), Err(Error::Revoked)));
    assert!(matches!(grants.delegate(&leaf, id(8), leaf.grant(9)), Err(Error::Revoked)));
    grants.prepare(&leaf, leaf.edit(20)).unwrap();
    owner.connected = true;
    provider.identity = id(61);
    assert!(matches!(grants.reconcile(&owner, id(10), &mut provider), Err(Error::Denied)));
    provider.identity = id(60);
    let first = grants.reconcile(&owner, id(10), &mut provider).unwrap();
    assert_eq!(provider.calls, [id(10), id(7), id(8)]);
    assert_eq!(first[&id(7)], State::Pending);
    assert_eq!(first[&id(8)], State::Pending);
    assert_eq!(first[&id(10)], State::Confirmed(Pin::digest(id(10).as_bytes())));
    assert_eq!(grants.withdraw(&owner, id(10)).unwrap(), first);
    provider.lost_reply = false;
    let done = grants.reconcile(&owner, id(10), &mut provider).unwrap();
    assert!(done.values().all(|v| matches!(v, State::Confirmed(_))));
    assert_eq!(grants.reconcile(&owner, id(10), &mut provider).unwrap(), done);
    assert_eq!(provider.calls, [id(10), id(7), id(8), id(7), id(8)]);
    assert_eq!(provider.bindings, [id(20)].into());
    owner.target.route = Route::Local;
    grants.issue(&owner, owner.grant(30)).unwrap();
    assert_eq!(grants.withdraw(&owner, id(30)).unwrap()[&id(30)], State::LocalOnly);
    assert!(matches!(grants.reconcile(&owner, id(30), &mut provider), Err(Error::Denied)));
}

#[test]
fn downstream_readback_requires_the_exact_principal_and_a_stable_provider() {
    use withdrawal::{Binding, Confirmation, Provider, State};

    struct Directory {
        provider: Uuid,
        calls: Vec<Uuid>,
        retry: bool,
    }

    impl Provider for Directory {
        fn identity(&self) -> Uuid {
            self.provider
        }

        fn withdraw_and_verify(&mut self, binding: &Binding) -> Option<Confirmation> {
            self.calls.push(binding.id);
            let mut proof = absent(binding);
            if !self.retry {
                match binding.id.as_u128() {
                    11 => proof.binding.subject.issuer = id(91),
                    12 => proof.binding.subject.role = Role::Runtime,
                    13 => proof.binding.subject.subject = id(99),
                    14 => self.provider = id(61),
                    _ => {}
                }
            }
            Some(proof)
        }
    }

    let (owner, child, leaf) = (Session::new(1), Session::new(2), Session::new(3));
    let mut grants = Grants::default();
    grants.issue(&owner, child.grant(10)).unwrap();
    for n in 11..=15 {
        grants.delegate(&child, id(10), leaf.grant(n)).unwrap();
    }
    grants.withdraw(&owner, id(10)).unwrap();
    let mut remote = Directory {
        provider: id(60),
        calls: Vec::new(),
        retry: false,
    };
    assert!(matches!(
        grants.reconcile(&owner, id(10), &mut remote),
        Err(Error::Denied)
    ));
    assert_eq!(remote.calls, [id(10), id(11), id(12), id(13), id(14)]);
    let report = grants.withdraw(&owner, id(10)).unwrap();
    assert!(matches!(report[&id(10)], State::Confirmed(_)));
    for n in 11..=15 {
        assert_eq!(report[&id(n)], State::Pending);
        assert!(matches!(grants.prepare(&leaf, leaf.edit(n)), Err(Error::Revoked)));
    }
    remote.calls.clear();
    remote.provider = id(60);
    remote.retry = true;
    let done = grants.reconcile(&owner, id(10), &mut remote).unwrap();
    assert_eq!(remote.calls, [id(11), id(12), id(13), id(14), id(15)]);
    assert!(done.values().all(|s| matches!(s, State::Confirmed(_))));
    assert!(grants.pending(&owner).is_empty());
}

#[test]
fn durable_withdrawal_replays_only_uncertain_bindings_without_restoring_access() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use withdrawal::{Binding, Confirmation, Provider, State};
    struct Remote(Vec<Uuid>);
    impl Provider for Remote {
        fn identity(&self) -> Uuid { id(60) }
        fn withdraw_and_verify(&mut self, binding: &Binding) -> Option<Confirmation> {
            self.0.push(binding.id);
            if binding.id == id(7) && self.0.len() == 2 {
                return None;
            }
            Some(absent(binding))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("private");
    let state = path.join("withdrawals.v1");
    let (owner, child, leaf) = (Session::new(1), Session::new(2), Session::new(3));
    let audience = owner.audience();
    let mut remote = Remote(Vec::new());
    let mut grants = Grants::create(&path, audience).unwrap();
    assert!(Grants::open(&path, audience).is_err());
    grants.issue(&owner, child.grant(10)).unwrap();
    grants.delegate(&child, id(10), leaf.grant(7)).unwrap();
    grants.issue(&owner, leaf.grant(20)).unwrap();
    let review = grants.prepare(&leaf, leaf.edit(20)).unwrap();
    grants.withdraw(&owner, id(10)).unwrap();
    drop(grants);
    assert!(Grants::open(&path, id(81)).is_err());
    let data = fs::read_to_string(&state).unwrap();
    for forbidden in ["limits","operations","src/main.js", &id(20).to_string()] {
        assert!(!data.contains(forbidden));
    }
    let mut grants = Grants::open(&path, audience).unwrap();
    assert_eq!(grants.pending(&owner), [id(10)].into());
    assert!(grants.pending(&leaf).is_empty());
    assert!(grants.reconcile(&leaf, id(10), &mut remote).is_err());
    assert!(remote.0.is_empty());
    assert!(matches!(grants.prepare(&leaf, leaf.edit(20)),Err(Error::Denied)));
    assert!(matches!(grants.issue(&owner, child.grant(10)),Err(Error::Conflict)));
    grants.issue(&owner, leaf.grant(20)).unwrap();
    assert!(grants.with_recheck(&leaf, review, |_| panic!("stale review")).is_err());
    let first = grants.reconcile(&owner, id(10), &mut remote).unwrap();
    assert_eq!(first[&id(7)], State::Pending);
    assert!(matches!(first[&id(10)],State::Confirmed(_)));
    grants.prepare(&leaf, leaf.edit(20)).unwrap();
    drop(grants);
    let mut grants = Grants::open(&path, audience).unwrap();
    assert_eq!(grants.pending(&owner),[id(10)].into());
    let done = grants.reconcile(&owner, id(10), &mut remote).unwrap();
    assert!(done.values().all(|s| matches!(s,State::Confirmed(_))));
    drop(grants);
    let mut grants = Grants::open(&path, audience).unwrap();
    assert!(grants.pending(&owner).is_empty());
    assert_eq!(grants.reconcile(&owner,id(10),&mut remote).unwrap(),done);
    assert_eq!(remote.0,[id(10),id(7),id(7)]);
    grants.issue(&owner, leaf.grant(40)).unwrap();
    fs::write(&state,b"broken").unwrap();
    assert!(matches!(grants.withdraw(&owner,id(40)),Err(Error::Journal)));
    assert!(matches!(grants.prepare(&leaf,leaf.edit(40)),Err(Error::Revoked)));
    assert!(matches!(grants.reconcile(&owner,id(40),&mut remote),Err(Error::Journal)));
    assert_eq!(remote.0.len(),3);
    drop(grants);
    assert!(Grants::open(&path,audience).is_err());
    fs::remove_file(state).unwrap();
    assert!(Grants::open(&path,audience).is_err());
    assert!(Grants::create(&path,audience).is_err());
}

#[test]
fn interrupted_provider_readback_is_reconciled_after_exit() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use withdrawal::{Binding, Confirmation, Provider, State};

    struct Directory(std::path::PathBuf);
    impl Provider for Directory {
        fn identity(&self) -> Uuid { id(60) }
        fn withdraw_and_verify(&mut self, binding: &Binding) -> Option<Confirmation> {
            assert_eq!(binding.id, id(7));
            let marker = self.0.join(binding.id.to_string());
            if marker.exists() {
                fs::remove_file(marker).unwrap();
                // The remote completed, but no confirmation reached the supervisor.
                std::process::exit(73);
            }
            Some(Confirmation {
                evidence: Pin::digest(b"verified absent"),
                ..absent(binding)
            })
        }
    }
    let (owner, child, leaf) = (Session::new(1), Session::new(2), Session::new(3));
    let audience = owner.audience();
    const LAB: &str = "BAY_SCOPE_TEST_PRIVATE_LAB";
    if let Some(path) = std::env::var_os(LAB) {
        let root = std::path::PathBuf::from(path);
        let mut grants = Grants::create(&root.join("ledger"), audience).unwrap();
        grants.issue(&owner, child.grant(10)).unwrap();
        grants.delegate(&child, id(10), leaf.grant(7)).unwrap();
        grants.issue(&owner, leaf.grant(20)).unwrap();
        grants.withdraw(&child, id(7)).unwrap();
        grants.reconcile(&child, id(7), &mut Directory(root)).unwrap();
        panic!("did not interrupt provider");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    for grant in [7, 20] {
        fs::write(root.join(id(grant).to_string()), b"active").unwrap();
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "interrupted_provider_readback_is_reconciled_after_exit"])
        .env(LAB, root).status().unwrap();
    assert_eq!(status.code(), Some(73));
    assert!(!root.join(id(7).to_string()).exists());
    let path = root.join("ledger");
    let mut grants = Grants::open(&path, audience).unwrap();
    assert_eq!(grants.pending(&child), [id(7)].into());
    assert!(grants.pending(&owner).is_empty());
    assert!(grants.prepare(&child, child.edit(10)).is_err());
    grants.issue(&owner, owner.grant(10)).unwrap();
    assert_eq!(grants.withdraw(&owner, id(10)).unwrap().len(), 1);
    let report = grants.reconcile(&child, id(7), &mut Directory(root.to_owned())).unwrap();
    assert_eq!(report[&id(7)], State::Confirmed(Pin::digest(b"verified absent")));
    assert_eq!(fs::read(root.join(id(20).to_string())).unwrap(), b"active");
    drop(grants);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Grants::open(&path, audience).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let file = path.join("withdrawals.v1");
    let link = root.join("alias");
    fs::hard_link(&file, &link).unwrap();
    assert!(Grants::open(&path, audience).is_err());
    fs::remove_file(&link).unwrap();
    fs::rename(&file, &link).unwrap();
    std::os::unix::fs::symlink(&link, &file).unwrap();
    assert!(Grants::open(&path, audience).is_err());
}

#[test]
fn a_review_does_not_follow_a_reissued_grant_into_another_session() {
    let user = Session::new(1);
    let mut original = Grants::default();
    original.issue(&user, user.grant(10)).unwrap();
    let review = original.prepare(&user, user.edit(10)).unwrap();
    original.withdraw(&user, id(10)).unwrap();
    drop(original);

    let mut replacement = Grants::default();
    replacement.issue(&user, user.grant(10)).unwrap();
    assert!(matches!(
        replacement.with_recheck(&user, review, |_| panic!("foreign review executed")),
        Err(Error::Denied)
    ));
    let fresh = replacement.prepare(&user, user.edit(10)).unwrap();
    assert_eq!(replacement.with_recheck(&user, fresh, |r| r.bytes).unwrap(), 4);
}

#[test]
fn current_limits_and_provider_rechecked_at_use() {
    let mut user = Session::new(1);
    let mut grants = Grants::default();
    grants.issue(&user, user.grant(10)).unwrap();
    let prepare = |u: &Session| grants.prepare(u, u.edit(10)).unwrap();
    let use_review = |u: &Session, r| grants.with_recheck(u, r, |_| panic!());
    let review = prepare(&user);
    user.connected = false;
    assert!(matches!(use_review(&user, review), Err(Error::Unavailable)));
    user.connected = true;
    let review = prepare(&user);
    user.task.max_bytes = 3;
    assert!(matches!(use_review(&user, review), Err(Error::TooLarge)));
    user.task.max_bytes = 4;
    let review = prepare(&user);
    user.now += 10;
    assert!(matches!(use_review(&user, review), Err(Error::Expired)));
    user.now = 99;
    let review = prepare(&user);
    user.now = 100;
    assert!(matches!(use_review(&user, review), Err(Error::Expired)));
    user.now = 1;
    let review = prepare(&user);
    user.policy = Pin::digest(b"new policy");
    assert!(matches!(use_review(&user, review), Err(Error::Stale)));
}

#[test]
fn no_implicit_create_history_cross_workspace_or_identity() {
    let mut user = Session::new(1);
    user.target.route = Route::Local;
    user.connected = false;
    let mut grants = Grants::default();
    grants.issue(&user, user.grant(10)).unwrap();
    for op in [Operation::Create, Operation::ReadHistory, Operation::Deploy, Operation::Apply] {
        let mut request = user.edit(10);
        request.operation = op;
        assert!(matches!(grants.prepare(&user, request), Err(Error::Denied)));
    }
    let mut other = user.edit(10);
    other.target.workspace = id(71);
    assert!(matches!(grants.prepare(&user, other), Err(Error::Denied)));
    let review = grants.prepare(&user, user.edit(10)).unwrap();
    user.who.role = Role::Verifier;
    assert!(matches!(grants.with_recheck(&user, review, |_| panic!()), Err(Error::Denied)));
}
