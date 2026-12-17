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
