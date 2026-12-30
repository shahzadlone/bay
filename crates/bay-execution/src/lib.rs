//! Private, host-side Bay protocol. A client must already own the registry.
//! No process inside a workspace receives this transport.
mod group;
pub use group::{
    ExportBlock, ExportState, GROUP_CHECK, GROUP_CHECK_MODEL, GROUP_CHECK_WINDOW, GROUP_EXPORTS,
    GROUP_INVENTORY, GROUP_TOOLS, GROUP_WRITER_CLOSURE, GROUP_WRITERS, GroupCheck,
    GroupCheckWindow, GroupExports, GroupInventory, GroupMember, GroupTools, GroupWriterClosure,
    GroupWriters, INVENTORY_UNKNOWNS, MemberCheck, MemberExport, MemberTools, Resource,
    WriterReview,
};
pub mod audit;
pub mod deadlines;
pub mod history;
pub mod peer_pause;
pub mod profiles;
mod progress;
pub mod repair;
pub mod requirements;
pub mod resources;
pub mod status;
pub mod terminals;
pub mod tools;
pub mod traffic;
pub mod trials;
pub mod wip;
pub use progress::{
    TRANSFER_ADVANCE, TRANSFER_AUTHORITY, TRANSFER_INSPECT, TRANSFER_JOURNAL, TRANSFER_LIMITS,
    TRANSFER_PUBLISH, TRANSFER_STAGE, TransferAuthority, TransferLimits, TransferMode,
    TransferPhase, TransferProgress,
};
mod pipes;
mod transfer;
pub use pipes::{Control, Deadline, Output};
pub use transfer::{Bundle, Entry, project_matches};
pub type Result<T, E = Error> = std::result::Result<T, E>;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("execution deadline expired before spawn")]
    Expired,
    #[error("execution I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed execution envelope: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unexpected or excessive frame")]
    Frame,
    #[error(
        "execution pipe lost framing; reconnect and check the previous receipt before retrying"
    )]
    Disconnected,
    #[error("incompatible execution protocol")]
    Unsupported,
    #[error("group inventory unavailable: {0:?}")]
    Group(State),
    #[error("transfer inspection unavailable: {0:?}")]
    Transfer(State),
    #[error("resource observation unavailable: {0:?}")]
    Resources(State),
    #[error("broker observation unavailable: {0:?}")]
    Traffic(State),
    #[error("terminal observation unavailable: {0:?}")]
    Terminals(State),
    #[error("workspace status unavailable: {0:?}")]
    Status(State),
    #[error("Trial inventory unavailable: {0:?}")]
    Trials(State),
    #[error("checkpoint history unavailable: {0:?}")]
    History(State),
    #[error("Git shelf unavailable: {0:?}")]
    Wip(State),
    #[error("saved route requirements unavailable: {0:?}")]
    Requirements(State),
    #[error("run-local route requirements unavailable: {0:?}")]
    RuntimeRequirements(State),
    #[error("staged tool inspection unavailable: {0:?}")]
    Tools(State),
    #[error("local peer pause verification unavailable: {0:?}")]
    PeerPause(State),
    #[error("profile update observation unavailable: {0:?}")]
    ProfileUpdates(State),
    #[error("broker journal observation unavailable: {0:?}")]
    Audit(State),
    #[error("saved grant deadlines unavailable: {0:?}")]
    Deadlines(State),
}
pub fn run(
    command: &mut std::process::Command,
    input: &[u8],
    control: Control<'_>,
) -> Result<Output> {
    if control.deadline.expired() {
        return Err(Error::Expired);
    }
    Ok(pipes::run(command, input, control)?)
}
/// Return false if either deadline elapsed before publication.
#[must_use = "an expired upload does not publish its staged tree"]
pub fn upload(
    root: &std::path::Path,
    bundle: &Bundle,
    data: &[u8],
    deadline: Option<Deadline>,
) -> Result<bool> {
    Ok(transfer::upload(root, bundle, data, &|| {
        !deadline.is_some_and(Deadline::expired)
    })?)
}
pub fn download(root: &std::path::Path, path: &str) -> Result<(Bundle, Vec<u8>)> {
    Ok(transfer::download(root, path)?)
}
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use uuid::Uuid;

pub const MAX_DATA: usize = 8 << 20;
pub const MAX_META: usize = 64 << 10;
pub const MAX_MS: u64 = 300_000;
/// Required only on a dedicated pipe bound to one membership revision.
pub const GROUP_READER: &str = "group_reader_v1";

pub const FEATURES: &[&str] = &[
    "process_draft_offline",
    "batch",
    "checkpoint_guard_v1",
    "project_guard_v1",
    "cancel",
    "receipt",
    "checkpoint",
    "transfer",
    "trial_batch",
    "trial_lifecycle",
    "trial_tools",
    "trial_model",
    GROUP_INVENTORY,
    GROUP_CHECK,
    GROUP_CHECK_WINDOW,
    GROUP_EXPORTS,
    GROUP_WRITERS,
];

#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub major: u16,
    pub required: Vec<String>,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Welcome {
    pub major: u16,
    pub features: Vec<String>,
    pub owner: String,
    pub max_data: usize,
    pub max_ms: u64,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub workspace: Uuid,
    pub owner: String,
    pub generation: u64,
    pub policy: String,
}

#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub request: Uuid,
    pub action: Action,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Provision {
    pub operation: Uuid,
    pub parent: Uuid,
    pub point: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub ttl: u64,
    pub approval: String,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Wip {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Traffic {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    History {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Retention {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    HistoryStorage {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Requirements {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    RuntimeRequirements {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Tools {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    PeerPause {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    ProfileUpdates {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Audit {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Deadlines {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Trials {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Status {
        owner: String,
        workspace: Uuid,
        generation: u64,
        git: bool,
    },
    Terminals {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    Resources {
        owner: String,
        workspace: Uuid,
        generation: u64,
    },
    TransferAdvance {
        owner: String,
        transfer: Uuid,
        verified_bytes: u64,
    },
    TransferInspect {
        owner: String,
        transfer: Uuid,
    },
    TransferRepairPreview {
        owner: String,
        transfer: Uuid,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        cursor: Option<(std::num::NonZeroU64, String)>,
    },
    TransferLimits {
        owner: String,
        transfer: Uuid,
    },
    TransferAuthority {
        owner: String,
        transfer: Uuid,
    },
    TransferJournal {
        owner: String,
        transfer: Uuid,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        expected: Option<String>,
    },
    TransferStage {
        owner: String,
        transfer: Uuid,
        verified_bytes: u64,
    },
    TransferPublish {
        owner: String,
        transfer: Uuid,
        verified_bytes: u64,
    },
    GroupInventory {
        owner: String,
        group: Uuid,
        revision: u64,
    },
    GroupWriters {
        owner: String,
        group: Uuid,
        revision: u64,
    },
    GroupTools {
        owner: String,
        group: Uuid,
        revision: u64,
    },
    GroupWriterClosure {
        owner: String,
        group: Uuid,
        revision: u64,
    },
    GroupCheck {
        owner: String,
        group: Uuid,
        revision: u64,
    },
    GroupCheckWindow {
        owner: String,
        group: Uuid,
        revision: u64,
        minimum_remaining_seconds: u64,
    },
    GroupCheckModel {
        owner: String,
        group: Uuid,
        revision: u64,
        minimum_remaining_seconds: u64,
    },
    GroupExports {
        owner: String,
        group: Uuid,
        revision: u64,
        max_age_seconds: u64,
    },
    Provision(Provision),
    Dispose {
        operation: Uuid,
        approval: String,
    },
    Inspect {
        workspace: Uuid,
    },
    Run {
        target: Target,
        operation: Uuid,
        task: Task,
    },
    RunAt {
        target: Target,
        operation: Uuid,
        task: Task,
        manifest_sha256: String,
    },
    DownloadAt {
        target: Target,
        path: String,
        manifest_sha256: String,
    },
    RunWithProject {
        target: Target,
        operation: Uuid,
        task: Task,
        manifest_sha256: String,
        entries: Vec<Entry>,
    },
    DownloadWithProject {
        target: Target,
        path: String,
        manifest_sha256: String,
        entries: Vec<Entry>,
    },
    Receipt {
        workspace: Uuid,
        operation: Uuid,
    },
    Cancel {
        target: Target,
        operation: Uuid,
    },
    Download {
        target: Target,
        path: String,
    },
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Task {
    Exec {
        argv: Vec<String>,
        timeout_ms: u64,
        limit: usize,
    },
    Upload {
        bundle: transfer::Bundle,
    },
    Checkpoint {},
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    Unsupported,
    PolicyDenied,
    Stale,
    Capacity,
    SetupFailed,
    TimedOut,
    Cancelled,
    Lost,
    Exited,
    CleanupPending,
    Running,
    Collected,
    CancelRequested,
}
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub elapsed_ms: u64,
    pub cpu_us: Option<u64>,
    pub peak_bytes: Option<u64>,
    pub input_bytes: usize,
    pub stdout_bytes: usize,
    pub stderr_bytes: usize,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub operation: Uuid,
    pub target: Target,
    pub digest: String,
    pub state: State,
    pub checkpoint: Option<String>,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub usage: Usage,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub request: Uuid,
    pub state: State,
    pub target: Option<Target>,
    pub receipt: Option<Receipt>,
    pub bundle: Option<transfer::Bundle>,
    pub replay: bool,
}
impl Reply {
    // A typed observation never carries execution metadata. On failure
    // the host also withholds the data, not merely its success status.
    fn observation(
        &self,
        out: &[u8],
        err: &[u8],
        limit: usize,
        failure: ObservationFailure,
    ) -> Result<()> {
        if !err.is_empty()
            || out.len() > limit
            || self.receipt.is_some()
            || self.target.is_some()
            || self.bundle.is_some()
            || self.replay
            || (self.state != State::Ready && !out.is_empty())
        {
            return Err(Error::Frame);
        }
        if self.state != State::Ready {
            return Err(failure(self.state));
        }
        Ok(())
    }

    pub fn new(request: Uuid, state: State) -> Self {
        Self {
            request,
            state,
            target: None,
            receipt: None,
            bundle: None,
            replay: false,
        }
    }
}

/// Every frame consists of a one-byte kind, big-endian u32 size and payload.
/// Even empty streams carry a frame: the end of a frame is explicit EOF.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Kind {
    Json = 1,
    Input = 2,
    Output = 3,
    Error = 4,
}
impl Kind {
    fn check(self, len: usize) -> io::Result<()> {
        let max = if matches!(self, Self::Json) {
            MAX_META
        } else {
            MAX_DATA
        };
        if len > max {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
    pub fn read(self, r: &mut impl Read) -> Result<Vec<u8>> {
        let mut header = [0; 5];
        r.read_exact(&mut header)?;
        if header[0] != self as u8 {
            return Err(Error::Frame);
        }
        let len = u32::from_be_bytes(header[1..].try_into().unwrap()) as usize;
        self.check(len)?;
        let mut bytes = vec![0; len];
        r.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    pub fn write(self, w: &mut impl Write, bytes: &[u8]) -> Result<()> {
        self.check(bytes.len())?;
        w.write_all(&[self as u8])?;
        w.write_all(&(bytes.len() as u32).to_be_bytes())?;
        Ok(w.write_all(bytes)?)
    }
}
pub fn read_json<T>(r: &mut impl Read) -> Result<T>
where
    T: DeserializeOwned,
{
    decode_object(&Kind::Json.read(r)?)
}
pub fn write_json(w: &mut impl Write, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    require_object(&bytes)?;
    Kind::Json.write(w, &bytes)
}

/// Client of an already-open host pipe. Calls are synchronous. Use a second
/// host pipe for cancellation or receipt lookup during a running command.
pub struct Client<R, W> {
    pipe: Option<(R, W)>,
    pub welcome: Welcome,
}
type ObservationFailure = fn(State) -> Error;

// Serde also accepts positional arrays for derived structs. Both envelopes
// and observations use named fields, regardless of declaration order.
fn require_object(bytes: &[u8]) -> Result<()> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(Error::Frame);
    }
    Ok(())
}

fn decode_object<T>(bytes: &[u8]) -> Result<T>
where
    T: DeserializeOwned,
{
    require_object(bytes)?;
    Ok(serde_json::from_slice(bytes)?)
}

impl<R, W> Client<R, W>
where
    R: Read,
    W: Write,
{
    pub fn connect(mut reader: R, mut writer: W, required: Vec<String>) -> Result<Self> {
        write_json(
            &mut writer,
            &Hello {
                major: 1,
                required: required.clone(),
            },
        )?;
        writer.flush()?;
        let welcome: Welcome = read_json(&mut reader)?;
        if welcome.major != 1 || !required.iter().all(|k| welcome.features.contains(k)) {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            pipe: Some((reader, writer)),
            welcome,
        })
    }
    fn observation<T>(
        &mut self,
        feature: &str,
        owner: &str,
        action: Action,
        failure: ObservationFailure,
    ) -> Result<T>
    where
        T: DeserializeOwned,
    {
        if !self.welcome.features.iter().any(|s| s == feature) {
            return Err(Error::Unsupported);
        }
        if self.welcome.owner != owner {
            return Err(failure(State::Stale));
        }
        let request = Request {
            request: Uuid::new_v4(),
            action,
        };
        let (reply, out, err) = self.call(&request, &[])?;
        reply.observation(&out, &err, MAX_META, failure)?;
        decode_object(&out)
    }

    /// Local size checks precede I/O. Once transmission starts, only a
    /// complete matching reply restores the pipe, even on a policy denial.
    pub fn call(&mut self, req: &Request, input: &[u8]) -> Result<(Reply, Vec<u8>, Vec<u8>)> {
        if self.pipe.is_none() {
            return Err(Error::Disconnected);
        }
        Kind::Input.check(input.len())?;
        let metadata = serde_json::to_vec(req)?;
        Kind::Json.check(metadata.len())?;
        let (mut reader, mut writer) = self.pipe.take().ok_or(Error::Disconnected)?;
        Kind::Json.write(&mut writer, &metadata)?;
        drop(metadata);
        Kind::Input.write(&mut writer, input)?;
        writer.flush()?;
        let reply: Reply = read_json(&mut reader)?;
        if reply.request != req.request {
            return Err(Error::Frame);
        }
        let out = Kind::Output.read(&mut reader)?;
        let err = Kind::Error.read(&mut reader)?;
        self.pipe = Some((reader, writer));
        Ok((reply, out, err))
    }
}

#[cfg(test)]
mod client_tests {
    use super::*;

    fn request() -> Request {
        Request {
            request: Uuid::new_v4(),
            action: Action::Inspect {
                workspace: Uuid::new_v4(),
            },
        }
    }

    fn response(id: Uuid, state: State) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_json(&mut bytes, &Reply::new(id, state)).unwrap();
        Kind::Output.write(&mut bytes, b"output").unwrap();
        Kind::Error.write(&mut bytes, b"error").unwrap();
        bytes
    }

    fn welcome() -> Welcome {
        Welcome {
            major: 1,
            features: vec![],
            owner: "test".into(),
            max_data: MAX_DATA,
            max_ms: MAX_MS,
        }
    }

    #[test]
    fn failed_observations_must_not_include_a_result() {
        let mut reply = Reply::new(Uuid::new_v4(), State::Stale);
        for failure in [
            Error::Transfer as ObservationFailure,
            Error::Group,
            Error::Resources,
            Error::Status,
        ] {
            assert!(matches!(
                reply.observation(b"{}", &[], MAX_META, failure),
                Err(Error::Frame)
            ));
            assert!(matches!(
                reply.observation(&[], b"details", MAX_META, failure),
                Err(Error::Frame)
            ));
            reply.replay = true;
            assert!(matches!(
                reply.observation(&[], &[], MAX_META, failure),
                Err(Error::Frame)
            ));
            reply.replay = false;
        }
        assert!(matches!(
            reply.observation(&[], &[], MAX_META, Error::Transfer),
            Err(Error::Transfer(State::Stale))
        ));
        reply.state = State::Ready;
        let graph = vec![b' '; MAX_META + 1];
        assert!(matches!(
            reply.observation(&graph, &[], MAX_META, Error::Status),
            Err(Error::Frame)
        ));
        reply
            .observation(&graph, &[], MAX_DATA, Error::Group)
            .unwrap();
    }

    #[test]
    fn negotiation_and_replies_require_named_envelopes() {
        let mut bytes = Vec::new();
        let positional = (1, Vec::<String>::new(), "test", MAX_DATA, MAX_MS);
        assert!(matches!(
            write_json(&mut bytes, &positional),
            Err(Error::Frame)
        ));
        assert!(bytes.is_empty());
        Kind::Json
            .write(&mut bytes, &serde_json::to_vec(&positional).unwrap())
            .unwrap();
        assert!(matches!(
            Client::connect(bytes.as_slice(), io::sink(), vec![]),
            Err(Error::Frame)
        ));

        let req = request();
        bytes.clear();
        Kind::Json
            .write(
                &mut bytes,
                br#" {"features":[],"owner":"test","max_ms":300000,"major":1,"max_data":8388608}"#,
            )
            .unwrap();
        let reply = (req.request, State::Ready, (), (), (), false);
        Kind::Json
            .write(&mut bytes, &serde_json::to_vec(&reply).unwrap())
            .unwrap();
        Kind::Output.write(&mut bytes, &[]).unwrap();
        Kind::Error.write(&mut bytes, &[]).unwrap();
        let mut client = Client::connect(bytes.as_slice(), io::sink(), vec![]).unwrap();
        assert!(matches!(client.call(&req, &[]), Err(Error::Frame)));
        assert!(matches!(client.call(&req, &[]), Err(Error::Disconnected)));
    }

    #[test]
    fn interrupted_reply_cannot_send_a_second_request() {
        let first = request();
        let next = request();
        let reply = response(first.request, State::Ready);
        let mut expected = Vec::new();
        write_json(&mut expected, &first).unwrap();
        Kind::Input.write(&mut expected, b"input").unwrap();
        let foreign = response(next.request, State::Ready);
        let mut wrong_kind = reply.clone();
        wrong_kind[0] = Kind::Output as u8;
        let mut malformed = reply.clone();
        malformed[5] = b'!';
        for bytes in (0..reply.len()).map(|n| &reply[..n]).chain([
            foreign.as_slice(),
            wrong_kind.as_slice(),
            malformed.as_slice(),
        ]) {
            let mut sent = Vec::new();
            let mut client = Client {
                pipe: Some((bytes, &mut sent)),
                welcome: welcome(),
            };
            assert!(client.call(&first, b"input").is_err());
            assert!(matches!(client.call(&next, &[]), Err(Error::Disconnected)));
            assert_eq!(sent, expected);
        }
    }

    #[test]
    fn failed_flush_never_replays_a_possibly_delivered_request() {
        struct LostFlush(Vec<u8>);
        impl Write for LostFlush {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        let req = request();
        let mut sent = LostFlush(Vec::new());
        let mut client = Client {
            pipe: Some((io::empty(), &mut sent)),
            welcome: welcome(),
        };
        assert!(
            matches!(client.call(&req, &[]), Err(Error::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe)
        );
        assert!(matches!(client.call(&req, &[]), Err(Error::Disconnected)));
        let mut frames = sent.0.as_slice();
        assert_eq!(
            read_json::<Request>(&mut frames).unwrap().request,
            req.request
        );
        assert!(Kind::Input.read(&mut frames).unwrap().is_empty());
        assert!(frames.is_empty());
    }

    #[test]
    fn partial_send_retires_the_pipe_but_local_refusal_and_complete_denial_do_not() {
        let first = request();
        let next = request();
        let mut bytes = response(first.request, State::PolicyDenied);
        bytes.extend(response(next.request, State::Ready));
        let mut small = [0; 3];
        let mut short = Client {
            pipe: Some((bytes.as_slice(), small.as_mut_slice())),
            welcome: welcome(),
        };
        assert!(matches!(short.call(&first, &[]), Err(Error::Io(_))));
        assert!(matches!(short.call(&next, &[]), Err(Error::Disconnected)));
        assert_eq!(small[0], Kind::Json as u8);

        let oversized = Request {
            request: Uuid::new_v4(),
            action: Action::Resources {
                owner: "x".repeat(MAX_META),
                generation: 1,
                workspace: Uuid::new_v4(),
            },
        };
        let mut sent = Vec::new();
        let mut client = Client {
            pipe: Some((bytes.as_slice(), &mut sent)),
            welcome: welcome(),
        };
        assert!(client.call(&oversized, &[]).is_err());
        assert_eq!(
            client.call(&first, &[]).unwrap().0.state,
            State::PolicyDenied
        );
        assert_eq!(client.call(&next, &[]).unwrap().0.state, State::Ready);
        let mut frames = sent.as_slice();
        for id in [first.request, next.request] {
            assert_eq!(read_json::<Request>(&mut frames).unwrap().request, id);
            assert!(Kind::Input.read(&mut frames).unwrap().is_empty());
        }
        assert!(frames.is_empty());
    }
}
