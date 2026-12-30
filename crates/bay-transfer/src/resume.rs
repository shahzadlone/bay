//! Host-only transport for an already encrypted backup. The verified
//! ciphertext prefix is the progress record; no counter can get ahead of it.
//! Publication moves that exact inode, leaving the sealed manifest as a receipt.
mod manifest;

use std::fs::{File, Metadata};
use std::io::{self, Seek, Write};
use std::num::NonZeroU64;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

use rustix::fs::{self as sys, FlockOperation, Mode, OFlags, RenameFlags};
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{Error, Result, storage};

const CHUNK: u64 = 1 << 20;
const PAYLOAD: &str = "payload";
const MANIFEST: &str = "manifest";
const CANCELLED: &str = "cancelled";
type Hash = [u8; 32];

fn journal_pin(value: &str) -> std::result::Result<Hash, &'static str> {
    let mut pin = [0; 32];
    if !bay_core::valid_digest(value) || hex::decode_to_slice(value, &mut pin).is_err() {
        return Err("expected a 64-character lowercase journal ID");
    }
    Ok(pin)
}

#[derive(clap::Args)]
pub(super) struct Args {
    #[arg(long)]
    key: PathBuf,
    #[arg(long, value_name = "NEW_ARCHIVE")]
    out: PathBuf,
    /// Pin the exact encrypted backup. Repeat this digest on every invocation.
    #[arg(long)]
    sha256: Option<String>,
    /// Preview a new copy or an existing Resume without writing or publishing.
    #[arg(short = 'n', long, conflicts_with_all = ["begin", "inspect"])]
    dry_run: bool,
    /// Retire this unpublished copy and release its payload space.
    #[arg(long, requires = "resume", conflicts_with_all = ["inspect","repair","max_chunks","bytes_per_second"])]
    cancel: bool,
    /// Cancel only the exact staged generation shown by --cancel --dry-run.
    #[arg(long, value_name = "DIGEST", requires_all = ["resume", "cancel"],
        conflicts_with_all = ["begin", "repair", "expect_repair", "after_chunk", "inspect",
                              "max_chunks", "through_chunk", "bytes_per_second", "stage_only", "publish_only"])]
    expect_cancel: Option<String>,
    /// Pick a UUID before the first call. Repeating Begin only inspects.
    // Clap can waive a required --resume when --begin conflicts with it.
    #[arg(long, value_name = "ID", conflicts_with_all = ["resume","inspect","cancel","repair","publish_only","after_chunk"])]
    begin: Option<Uuid>,
    /// Refetch damaged staging chunks; never patch a published destination.
    #[arg(long, requires = "resume", conflicts_with_all = ["inspect","max_chunks"])]
    repair: bool,
    /// List missing ranges strictly after this chunk in a repair preview.
    #[arg(long, value_name = "N", requires_all = ["resume","repair","dry_run"], conflicts_with_all = ["inspect","cancel","max_chunks","through_chunk","publish_only"])]
    after_chunk: Option<NonZeroU64>,
    /// Require the complete repair map and options from a prior preview.
    #[arg(long, value_name = "DIGEST", requires_all = ["resume","repair"], conflicts_with_all = ["begin","inspect","cancel","max_chunks","through_chunk","publish_only"])]
    expect_repair: Option<String>,
    /// Continue or reverify a completed copy with the same source and destination.
    #[arg(long, value_name = "ID")]
    resume: Option<Uuid>,
    /// Authenticate just the immutable journal identity, not copy progress.
    #[arg(long, requires="resume", conflicts_with_all=["begin","dry_run","inspect","repair","cancel","stage_only","publish_only","max_chunks","through_chunk","bytes_per_second","expect_resume","expect_repair","expect_cancel","after_chunk"])]
    journal_id: bool,
    /// Require the same authenticated journal as a previous connection.
    #[arg(long,requires="resume",conflicts_with="begin",value_name="DIGEST",value_parser=journal_pin)]
    expect_journal: Option<Hash>,
    /// Match the staged generation and copy options of a Resume preview.
    #[arg(long, value_name = "DIGEST", requires = "resume", conflicts_with_all = ["begin", "inspect", "cancel", "repair", "after_chunk", "expect_cancel", "expect_repair"])]
    expect_resume: Option<String>,
    /// Authenticate progress without copying, finalizing or publishing.
    #[arg(long, requires = "resume", conflicts_with_all = ["max_chunks", "bytes_per_second"])]
    inspect: bool,
    /// Verify the full copy but leave publication to a separate Resume.
    #[arg(long, conflicts_with_all = ["inspect", "cancel"])]
    stage_only: bool,
    /// Publish a complete verified stage; never append or repair payload bytes.
    #[arg(long, requires = "resume", conflicts_with_all = ["stage_only", "inspect", "cancel", "repair", "max_chunks", "through_chunk", "bytes_per_second"])]
    publish_only: bool,
    /// Pause after at most N additional 1 MiB chunks (default: finish).
    #[arg(long, value_name = "N")]
    max_chunks: Option<NonZeroU64>,
    /// Stop at an absolute chunk count, even on a repeated Resume.
    #[arg(long,value_name="N",conflicts_with_all=["max_chunks","inspect","cancel","repair"])]
    through_chunk: Option<NonZeroU64>,
    /// Pace new destination writes in bytes per second for this invocation.
    #[arg(long, value_name = "BYTES")]
    bytes_per_second: Option<NonZeroU64>,
    archive: PathBuf,
}

#[derive(Serialize)]
pub(super) struct Progress {
    transfer_id: Uuid,
    phase: &'static str,
    chunk_bytes: u64,
    total_bytes: u64,
    reused_bytes: u64,
    copied_bytes: u64,
    #[serde(skip_serializing_if = "zero")]
    repaired_bytes: u64,
    #[serde(skip_serializing_if = "zero")]
    reused_tail_bytes: u64,
    verified_bytes: u64,
    missing_bytes: u64,
    total_chunks: u64,
    reused_chunks: u64,
    copied_chunks: u64,
    verified_chunks: u64,
    missing_chunks: u64,
}

fn zero(n: &u64) -> bool {
    *n == 0
}

impl Progress {
    fn new(id: Uuid, total: u64, reused: u64, verified: u64) -> Self {
        let total_chunks = total.div_ceil(CHUNK);
        let reused_chunks = reused.div_ceil(CHUNK);
        let verified_chunks = verified.div_ceil(CHUNK);
        Self {
            transfer_id: id,
            phase: if verified == total {
                "complete"
            } else {
                "paused"
            },
            chunk_bytes: CHUNK,
            total_bytes: total,
            reused_bytes: reused,
            copied_bytes: verified - reused,
            repaired_bytes: 0,
            reused_tail_bytes: 0,
            verified_bytes: verified,
            missing_bytes: total - verified,
            total_chunks,
            reused_chunks,
            copied_chunks: verified_chunks - reused_chunks,
            verified_chunks,
            missing_chunks: total_chunks - verified_chunks,
        }
    }
}

/// Operator-selected host paths stay on the host. The observer cannot create
/// a transfer, resume it or select another receipt from a client request.
pub struct TransferObserver(Args, std::sync::OnceLock<Hash>);

#[derive(clap::Parser)]
#[command(name = "bay adapter transfer")]
struct Binding {
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    resume: Uuid,
    #[arg(long)]
    sha256: Option<String>,
    archive: PathBuf,
}

impl TransferObserver {
    pub fn bind(args: &[String]) -> Result<Self> {
        use clap::Parser;
        Ok(Self::new(Binding::try_parse_from(args)?))
    }

    fn new(host: Binding) -> Self {
        Self(
            Args {
                key: host.key,
                out: host.out,
                archive: host.archive,
                resume: Some(host.resume),
                journal_id: false,
                expect_journal: None,
                expect_resume: None,
                sha256: host.sha256,
                dry_run: false,
                cancel: false,
                expect_cancel: None,
                begin: None,
                repair: false,
                after_chunk: None,
                expect_repair: None,
                inspect: true,
                stage_only: false,
                publish_only: false,
                bytes_per_second: None,
                max_chunks: None,
                through_chunk: None,
            },
            std::sync::OnceLock::new(),
        )
    }

    pub fn matches(&self, id: Uuid) -> bool {
        self.0.resume == Some(id)
    }

    /// Authenticate the immutable manifest, not the current payload. A later
    /// request on this connection cannot switch to another journal.
    pub fn bind_journal(&self, root: &Path, id: Uuid, expected: Option<&str>) -> Result<String> {
        if !self.matches(id) {
            return Err(Error::ResumeChanged);
        }
        let args = &self.0;
        let key = storage::key(&args.key)?;
        let plan = Plan::new(root, args)?;
        let identity = Stage::review_identity(&plan, args, &key)?;
        let digest = hex::encode(identity);
        if expected.is_some_and(|pin| pin != digest) || self.1.get_or_init(|| identity) != &identity
        {
            return Err(Error::ResumeChanged);
        }
        Ok(digest)
    }

    pub fn journal_bound(&self) -> bool {
        self.1.get().is_some()
    }

    pub fn inspect(&self, root: &Path) -> Result<Vec<u8>> {
        let key = storage::key(&self.0.key)?;
        let plan = Plan::new(root, &self.0)?;
        Ok(serde_json::to_vec(&copy(
            root,
            &self.0,
            &key,
            plan,
            self.1.get(),
        )?)?)
    }
}

/// Separate, read-only repair evidence. No launcher paths or free-space
/// measurements cross the pipe. The caller can never request a write.
pub struct RepairObserver {
    journal: TransferObserver,
}

impl RepairObserver {
    pub fn bind(args: &[String]) -> Result<Self> {
        let mut journal = TransferObserver::bind(args)?;
        journal.0.inspect = false;
        journal.0.dry_run = true;
        journal.0.repair = true;
        Ok(Self { journal })
    }

    pub fn bind_journal(&self, root: &Path, id: Uuid, expected: Option<&str>) -> Result<String> {
        self.journal.bind_journal(root, id, expected)
    }

    pub fn journal_bound(&self) -> bool {
        self.journal.journal_bound()
    }

    pub fn page(
        &mut self,
        root: &Path,
        id: Uuid,
        cursor: Option<(NonZeroU64, String)>,
    ) -> Result<Vec<u8>> {
        if !self.journal.matches(id) || id.is_nil() {
            return Err(Error::RepairChanged);
        }
        let args = &mut self.journal.0;
        (args.after_chunk, args.expect_repair) = cursor.unzip();
        let key = storage::key(&args.key)?;
        let plan = Plan::new(root, args)?;
        let stage = Stage::resume(&plan, &key, true)?;
        if stage.published
            || stage.cancelled
            || self
                .journal
                .1
                .get()
                .is_some_and(|pin| *pin != stage.identity(&plan))
        {
            return Err(Error::RepairChanged);
        }
        let Outcome::RepairPreview {
            transfer_id,
            repair_id,
            total_bytes,
            staged_bytes,
            repair_bytes,
            missing_chunks,
            missing_bytes,
            missing_chunk_ranges,
            omitted_ranges,
            ..
        } = preview_repair(stage, &plan, args, &key)?
        else {
            return Err(Error::RepairChanged);
        };
        Ok(serde_json::to_vec(&serde_json::json!({
            "transfer_id":transfer_id, "repair_id":repair_id,
            "after_chunk":args.after_chunk, "total_bytes":total_bytes,
            "staged_bytes":staged_bytes, "repair_bytes":repair_bytes,
            "missing_bytes":missing_bytes, "missing_chunks":missing_chunks,
            "missing_chunk_ranges":missing_chunk_ranges, "omitted_ranges":omitted_ranges,
        }))?)
    }
}

/// Explicit launcher authority for one already pinned journal. Never offered
/// by the read-only transfer observer.
pub struct TransferStep {
    observer: TransferObserver,
    through_chunk: Option<NonZeroU64>,
    expect_resume: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TransferAuthority {
    Advance,
    Stage,
    Publish,
}

fn required_chunk(offset: u64, size: u64) -> u64 {
    if offset == size {
        size.div_ceil(CHUNK)
    } else {
        offset / CHUNK + 1
    }
}

impl TransferStep {
    pub fn bind(args: &[String]) -> Result<Self> {
        use clap::Parser;
        #[derive(Parser)]
        #[command(name = "bay adapter advance")]
        struct Advance {
            #[command(flatten)]
            host: Binding,
            #[arg(long, conflicts_with = "through_chunk")]
            expect_resume: Option<String>,
            #[arg(long)]
            stage_only: bool,
            #[arg(long, conflicts_with_all = ["stage_only", "through_chunk", "bytes_per_second"])]
            publish_only: bool,
            #[arg(long)]
            through_chunk: Option<NonZeroU64>,
            #[arg(long)]
            bytes_per_second: Option<NonZeroU64>,
        }
        let opts = Advance::try_parse_from(args)?;
        let mut observer = TransferObserver::new(opts.host);
        if !observer
            .0
            .sha256
            .as_deref()
            .is_some_and(bay_core::valid_digest)
        {
            return Err(Error::WrongDigest);
        }
        if opts
            .expect_resume
            .as_deref()
            .is_some_and(|pin| !bay_core::valid_digest(pin))
        {
            return Err(Error::ResumeChanged);
        }
        if !opts.publish_only {
            observer.0.max_chunks = NonZeroU64::new(1);
        }
        observer.0.stage_only = opts.stage_only;
        observer.0.publish_only = opts.publish_only;
        observer.0.bytes_per_second = opts.bytes_per_second;
        Ok(Self {
            observer,
            through_chunk: opts.through_chunk,
            expect_resume: opts.expect_resume,
        })
    }

    pub fn authority(&self) -> TransferAuthority {
        if self.observer.0.stage_only {
            TransferAuthority::Stage
        } else if self.observer.0.publish_only {
            TransferAuthority::Publish
        } else {
            TransferAuthority::Advance
        }
    }

    pub fn expect_resume(&self) -> Option<&str> {
        self.expect_resume.as_deref()
    }

    pub fn through_chunk(&self) -> Option<NonZeroU64> {
        self.through_chunk
    }

    pub fn bytes_per_second(&self) -> Option<NonZeroU64> {
        self.observer.0.bytes_per_second
    }

    pub fn observer(&self) -> &TransferObserver {
        &self.observer
    }

    pub fn advance(&self, root: &Path, expected: u64) -> Result<Option<Vec<u8>>> {
        let args = &self.observer.0;
        let key = storage::key(&args.key)?;
        let plan = Plan::new(root, args)?;
        let stage = Stage::resume(&plan, &key, args.publish_only)?;
        if self
            .observer
            .1
            .get()
            .is_some_and(|pin| *pin != stage.identity(&plan))
        {
            return Err(Error::ResumeChanged);
        }
        if stage.cancelled || stage.published {
            return Ok(None);
        }
        // Compare under the journal lock. Only a complete final chunk can
        // have an unaligned verified offset. copy authenticates all prior
        // chunks before extending the prefix, including any torn tail.
        let present = stage.admit_resume(&plan, args, &key, self.expect_resume.as_deref())?;
        let offset = if present == plan.size {
            present
        } else {
            present / CHUNK * CHUNK
        };
        if expected != offset {
            return Ok(None);
        }
        if args.publish_only {
            if offset != plan.size {
                return Ok(None);
            }
            let status = stage.publish_verified(&plan, args, &key)?;
            return Ok(Some(serde_json::to_vec(&status)?));
        }
        // Absolute ceiling survives reconnect. A staged final chunk still
        // needs its own authorization before publishing, even at exact MiB.
        if args.stage_only && present == plan.size {
            return Err(Error::ProgressLimit);
        }
        let requested = required_chunk(offset, plan.size);
        if self
            .through_chunk
            .is_some_and(|limit| requested > limit.get())
        {
            return Err(Error::ProgressLimit);
        }
        let progress = stage.publish_step(&plan, args, &key, present)?;
        let mut observed = Progress::new(
            plan.id,
            plan.size,
            progress.verified_bytes,
            progress.verified_bytes,
        );
        observed.phase = progress.phase;
        Ok(Some(serde_json::to_vec(&observed)?))
    }
}

enum CopyPass<'a> {
    Preview,
    // Remember only damaged offsets, in scan order, including a torn prefix.
    AdmitRepair(&'a mut Vec<u64>),
    Write { remaining: u64, damage: &'a [u64] },
}

impl CopyPass<'_> {
    fn observe(&mut self, offset: u64, damaged: bool) -> Result<()> {
        match self {
            Self::AdmitRepair(offsets) if damaged => offsets.push(offset),
            Self::Write { damage, .. } => {
                if damaged != (damage.first() == Some(&offset)) {
                    return Err(Error::RepairChanged);
                }
                if damaged {
                    *damage = &damage[1..];
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn charge(&mut self, bytes: u64) -> Result<bool> {
        let Self::Write { remaining, .. } = self else {
            return Ok(false);
        };
        // A second damaged range discovered after admission cannot enlarge
        // the authorized write set beyond the bytes checked for headroom.
        *remaining = remaining.checked_sub(bytes).ok_or(Error::Space)?;
        Ok(true)
    }
}

// Range accounting is not a durable progress report. A preview authenticates
// the proposed replacements but never counts them as verified staging bytes.
struct Ranges {
    end: u64,
    reused: u64,
    repaired: u64,
    tail: u64,
    first_damaged_chunk: Option<u64>,
    repair_id: Option<String>,
    gaps: Gaps,
}

// One-based inclusive bounds. Keep tracking adjacent omissions after the
// display limit so a long missing suffix counts as a single omitted range.
#[derive(Default)]
struct Gaps {
    after: u64,
    ranges: Vec<[u64; 2]>,
    last: Option<u64>,
    omitted: u64,
}

impl Gaps {
    fn record(&mut self, chunk: u64) {
        const LIMIT: usize = 32;
        if chunk <= self.after {
            return;
        }
        if self.last == Some(chunk - 1) {
            if self.omitted == 0 {
                if let Some(range) = self.ranges.last_mut() {
                    range[1] = chunk;
                }
            }
        } else if self.ranges.len() < LIMIT {
            self.ranges.push([chunk, chunk]);
        } else {
            self.omitted += 1;
        }
        self.last = Some(chunk);
    }
}

struct Plan<'a> {
    root: &'a Path,
    id: Uuid,
    source: File,
    size: u64,
    binding: Hash,
    expected_journal: Option<Hash>,
    out: storage::Output,
    stage: PathBuf,
}

impl<'a> Plan<'a> {
    fn new(root: &'a Path, args: &Args) -> Result<Self> {
        let id = args.resume.or(args.begin).unwrap_or_else(Uuid::new_v4);
        if id.is_nil() {
            return Err(Error::Transfer);
        }
        let source = storage::archive(&args.archive)?;
        let meta = source.metadata()?;
        let out = if args.resume.is_some() || args.begin.is_some() {
            storage::Output::resume_target(root, &args.out)?
        } else {
            storage::Output::new(root, &args.out, false)?
        };
        let binding =
            manifest::binding(id, &args.archive, &meta, out.path(), args.sha256.as_deref())?;
        let stage = out.path().with_file_name(format!(".bay-transfer-{id}"));
        if stage == out.path() {
            return Err(Error::Output);
        }
        Ok(Self {
            root,
            id,
            source,
            size: meta.len(),
            binding,
            expected_journal: args.expect_journal,
            out,
            stage,
        })
    }

    fn recheck(&self, args: &Args) -> Result<()> {
        let meta = self.source.metadata()?;
        let destination = storage::Output::resume_target(self.root, &args.out)?;
        if manifest::binding(
            self.id,
            &args.archive,
            &meta,
            destination.path(),
            args.sha256.as_deref(),
        )? != self.binding
        {
            return Err(Error::Transfer);
        }
        Ok(())
    }
}

fn lock(path: &Path) -> Result<File> {
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir = File::from(sys::open(path, flags, Mode::empty())?);
    let meta = dir.metadata()?;
    if meta.uid() != rustix::process::getuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Err(Error::Transfer);
    }
    sys::flock(&dir, FlockOperation::NonBlockingLockExclusive)?;
    Ok(dir)
}

// Relative journal members and the absolute published destination must all
// be single-link private files on the journal's filesystem.
fn member(dir: &File, name: impl AsRef<Path>, access: OFlags) -> Result<File> {
    let flags = access | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = File::from(sys::openat(
        dir,
        name.as_ref(),
        flags,
        Mode::RUSR | Mode::WUSR,
    )?);
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o077 != 0
        || meta.nlink() != 1
        || meta.dev() != dir.metadata()?.dev()
    {
        return Err(Error::Transfer);
    }
    Ok(file)
}

#[derive(Serialize)]
pub(super) struct JournalSpace {
    available_bytes: u64,
    reserve_bytes: u64,
    shortfall_bytes: u64,
    available_inodes: Option<u64>,
    required_inodes: u64,
    shortfall_inodes: Option<u64>,
}

impl JournalSpace {
    fn inspect(plan: &Plan) -> Result<Self> {
        let parent = File::open(plan.out.path().parent().ok_or(Error::Output)?)?;
        plan.out.check_parent(&parent)?;
        let stat = sys::fstatvfs(&parent)?;
        Self::estimate(
            plan.size + manifest::sealed_bytes(plan.size),
            stat.f_bavail.saturating_mul(stat.f_frsize),
            (stat.f_files != 0).then_some(stat.f_favail),
        )
    }

    fn estimate(bytes: u64, available_bytes: u64, available_inodes: Option<u64>) -> Result<Self> {
        // A directory, payload and sealed manifest, plus four spare inodes.
        // Publication renames the payload rather than allocating another file.
        let required_inodes = 3_u64 + 4;
        Ok(Self {
            available_bytes,
            reserve_bytes: storage::RESERVE,
            shortfall_bytes: storage::shortfall(available_bytes, bytes)?,
            available_inodes,
            required_inodes,
            shortfall_inodes: available_inodes.map(|n| required_inodes.saturating_sub(n)),
        })
    }

    fn admit(&self) -> Result<()> {
        if self.shortfall_bytes != 0 {
            return Err(Error::Space);
        }
        if self.shortfall_inodes.is_some_and(|n| n != 0) {
            return Err(Error::JournalInodes);
        }
        Ok(())
    }
}

struct Stage {
    dir: File,
    payload: File,
    manifest: Metadata,
    chunks: Vec<Hash>,
    published: bool,
    cancelled: bool,
}

impl Stage {
    fn begin(root: &Path, args: &Args, plan: &Plan, key: &[u8; 32]) -> Result<Self> {
        plan.out.require_new()?;
        let chunks = manifest::scan(&plan.source, key, plan.size, args.sha256.as_deref())?;
        plan.recheck(args)?;
        JournalSpace::inspect(plan)?.admit()?;
        let journal = storage::Output::new(root, &plan.stage, false)?;
        let temp = journal.stage()?;
        let dir = lock(temp.dir.path())?;
        let create = OFlags::CREATE | OFlags::EXCL;
        let payload = member(&dir, PAYLOAD, create | OFlags::RDWR)?;
        payload.sync_all()?;
        let mut file = member(&dir, MANIFEST, create | OFlags::WRONLY)?;
        manifest::seal(&mut file, key, plan.binding, &payload, &chunks)?;
        let manifest = file.metadata()?;
        journal.install(temp, &|| {
            plan.recheck(args)?;
            plan.out.require_new()?;
            if !storage::key(&args.key).is_ok_and(|current| *current == *key) {
                return Err(Error::RecoveryKeyChanged);
            }
            Ok(())
        })?;
        let stage = Self {
            dir,
            payload,
            manifest,
            chunks,
            published: false,
            cancelled: false,
        };
        // Keep a lost first reply recoverable without trusting a later lookup
        // of the UUID. The hint itself must not authorize another write.
        writeln!(
            io::stderr().lock(),
            "bay transfer: --resume {} --inspect --expect-journal {}",
            plan.id,
            hex::encode(stage.identity(plan))
        )?;
        Ok(stage)
    }

    fn review_identity(plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<Hash> {
        let stage = Self::resume(plan, key, true)?;
        stage.recheck(plan, args, key)?;
        stage.check_name(&stage.payload.metadata()?, plan)?;
        Ok(stage.identity(plan))
    }

    fn resume(plan: &Plan, key: &[u8; 32], inspect: bool) -> Result<Self> {
        let dir = lock(&plan.stage)?;
        // The rename is the commit point. Never accept an occupied target
        // while the staged payload exists, or fall back on any other error.
        let access = if inspect {
            OFlags::RDONLY
        } else {
            OFlags::RDWR
        };
        let present = |name| match member(&dir, name, access) {
            Ok(file) => Ok(Some(file)),
            Err(Error::Filesystem(rustix::io::Errno::NOENT)) => Ok(None),
            Err(e) => Err(e),
        };
        let (payload, published, cancelled) = match (present(PAYLOAD)?, present(CANCELLED)?) {
            (Some(payload), None) => {
                plan.out.require_new()?;
                (payload, false, false)
            }
            (None, Some(retired)) => (retired, false, true),
            (None, None) => (member(&dir, plan.out.path(), OFlags::RDONLY)?, true, false),
            (Some(_), Some(_)) => return Err(Error::Transfer),
        };
        let mut file = member(&dir, MANIFEST, OFlags::RDONLY)?;
        let manifest = file.metadata()?;
        let chunks = manifest::load(&mut file, key, plan.binding, &payload, plan.size)?;
        if !published {
            // Begin may have stopped between installing the journal and
            // syncing its directory entry. Fence every continuation first.
            File::open(plan.stage.parent().ok_or(Error::Output)?)?.sync_all()?;
        }
        let stage = Self {
            dir,
            payload,
            manifest,
            chunks,
            published,
            cancelled,
        };
        if plan
            .expected_journal
            .is_some_and(|pin| pin != stage.identity(plan))
        {
            return Err(Error::JournalChanged);
        }
        Ok(stage)
    }

    fn recheck(&self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<()> {
        plan.recheck(args)?;
        let named = plan.stage.symlink_metadata()?;
        let opened = self.dir.metadata()?;
        let manifest = member(&self.dir, MANIFEST, OFlags::RDONLY)?.metadata()?;
        // A reconnect must find exactly the same journal state. Reject even
        // dangling names rather than treating an unusable member as absent.
        for (name, expected) in [
            (PAYLOAD, !self.published && !self.cancelled),
            (CANCELLED, self.cancelled),
        ] {
            if !expected
                && !matches!(
                    sys::statat(&self.dir, name, sys::AtFlags::SYMLINK_NOFOLLOW),
                    Err(rustix::io::Errno::NOENT)
                )
            {
                return Err(Error::Transfer);
            }
        }
        if !named.is_dir()
            || named.mode() & 0o077 != 0
            || named.uid() != rustix::process::getuid().as_raw()
            || (named.dev(), named.ino()) != (opened.dev(), opened.ino())
            || self.manifest.ino() != manifest.ino()
            || self.manifest.ctime() != manifest.ctime()
            || self.manifest.ctime_nsec() != manifest.ctime_nsec()
            || self.manifest.len() != manifest.len()
            || *storage::key(&args.key)? != *key
        {
            return Err(Error::Transfer);
        }
        Ok(())
    }

    // The sealed manifest is immutable across append, cancellation and
    // publication. Do not include mutable payload length or timestamps.
    fn identity(&self, plan: &Plan) -> Hash {
        let mut hash = Sha256::new();
        hash.update(b"bay.transfer.journal.v1");
        hash.update(plan.binding);
        hash.update(self.manifest.dev().to_be_bytes());
        hash.update(self.manifest.ino().to_be_bytes());
        hash.update(self.manifest.ctime().to_be_bytes());
        hash.update(self.manifest.ctime_nsec().to_be_bytes());
        hash.finalize().into()
    }

    fn review_hash(&self, domain: &[u8], plan: &Plan, before: &Metadata) -> Sha256 {
        let mut hash = Sha256::new();
        hash.update(domain);
        hash.update(plan.binding);
        hash.update([u8::from(self.cancelled)]);
        for meta in [&self.manifest, before] {
            hash.update(meta.dev().to_be_bytes());
            hash.update(meta.ino().to_be_bytes());
            hash.update(meta.len().to_be_bytes());
            hash.update(meta.ctime().to_be_bytes());
            hash.update(meta.ctime_nsec().to_be_bytes());
        }
        hash
    }

    // Check before extending or publishing. The manifest still authenticates
    // each chunk; this comparison cannot authorize damaged bytes.
    fn resume_review(
        &self,
        plan: &Plan,
        args: &Args,
        before: &Metadata,
        expected: Option<&str>,
    ) -> Result<String> {
        if self.cancelled || self.published {
            return Err(Error::ResumeChanged);
        }
        let mut hash = self.review_hash(b"bay.transfer.resume.v1", plan, before);
        hash.update([u8::from(args.stage_only), u8::from(args.publish_only)]);
        for limit in [args.max_chunks, args.through_chunk, args.bytes_per_second] {
            hash.update(limit.map_or(0, NonZeroU64::get).to_be_bytes());
        }
        let id = format!("{:x}", hash.finalize());
        if expected.is_some_and(|pin| pin != id) {
            return Err(Error::ResumeChanged);
        }
        Ok(id)
    }

    fn admit_resume(
        &self,
        plan: &Plan,
        args: &Args,
        key: &[u8; 32],
        expected: Option<&str>,
    ) -> Result<u64> {
        let before = self.payload.metadata()?;
        if expected.is_some() {
            self.resume_review(plan, args, &before, expected)?;
            self.recheck(plan, args, key)?;
            self.check_name(&before, plan)?;
        }
        Ok(before.len())
    }

    // Cancellation can discard corrupt staging. Bind the observed generation
    // and allocation, not a claim that these bytes verified as a backup.
    fn cancel_review(
        &self,
        plan: &Plan,
        args: &Args,
        key: &[u8; 32],
    ) -> Result<(Metadata, String)> {
        if self.cancelled {
            self.dir.sync_all()?;
        }
        self.payload.sync_all()?;
        let before = self.payload.metadata()?;
        self.recheck(plan, args, key)?;
        if !self.cancelled {
            plan.out.require_new()?;
        }
        self.check_name(&before, plan)?;
        let mut hash = self.review_hash(b"bay.transfer.cancel.v1", plan, &before);
        hash.update(before.blocks().to_be_bytes());
        let id = format!("{:x}", hash.finalize());
        if args
            .expect_cancel
            .as_ref()
            .is_some_and(|expected| *expected != id)
        {
            return Err(Error::CancelChanged);
        }
        Ok((before, id))
    }

    fn retire(mut self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<Progress> {
        if args.expect_cancel.is_some() {
            self.cancel_review(plan, args, key)?;
        } else {
            self.recheck(plan, args, key)?;
            self.check_name(&self.payload.metadata()?, plan)?;
        }
        if args.cancel && !self.cancelled {
            plan.out.require_new()?;
            sys::renameat_with(
                &self.dir,
                PAYLOAD,
                &self.dir,
                CANCELLED,
                RenameFlags::NOREPLACE,
            )?;
            self.cancelled = true;
        }
        // The rename is the decision. Persist it before reclaiming space
        // or acknowledging an interrupted Cancel on a fresh connection.
        self.dir.sync_all()?;
        if args.cancel && self.payload.metadata()?.len() != 0 {
            self.payload.set_len(0)?;
        }
        self.payload.sync_all()?;
        self.recheck(plan, args, key)?;
        let meta = self.payload.metadata()?;
        self.check_name(&meta, plan)?;
        let mut progress = Progress::new(plan.id, plan.size, 0, 0);
        progress.phase = if meta.len() == 0 {
            "cancelled"
        } else {
            "cancelling"
        };
        Ok(progress)
    }

    fn check(&self, offset: u64, buf: &mut [u8], digest: &Hash) -> Result<()> {
        self.payload.read_exact_at(buf, offset)?;
        if Hash::from(Sha256::digest(buf)) != *digest {
            return Err(Error::Chunk);
        }
        Ok(())
    }

    // Never write a source range until its full chunk has authenticated.
    // A cut during repair is still detectable against the original manifest.
    fn authenticate(
        &self,
        source: &File,
        offset: u64,
        partial: usize,
        buf: &mut [u8],
        args: &Args,
    ) -> Result<usize> {
        let digest = self.chunks[(offset / CHUNK) as usize];
        let prior = if partial > 0 {
            self.payload.read_exact_at(&mut buf[..partial], offset)?;
            Some(Sha256::digest(&buf[..partial]))
        } else {
            None
        };
        source.read_exact_at(buf, offset)?;
        if Hash::from(Sha256::digest(&*buf)) != digest {
            return Err(Error::Chunk);
        }
        let keep = if prior.is_some_and(|hash| Sha256::digest(&buf[..partial]) != hash) {
            if !args.repair {
                return Err(Error::Chunk);
            }
            0
        } else {
            partial
        };
        Ok(keep)
    }

    fn fetch(
        &self,
        source: &File,
        offset: u64,
        partial: usize,
        buf: &mut [u8],
        args: &Args,
        pass: &mut CopyPass<'_>,
    ) -> Result<usize> {
        let keep = self.authenticate(source, offset, partial, buf, args)?;
        // Complete chunks were checked in ranges. Only a torn prefix
        // needs a comparison against the authenticated source here.
        if partial > 0 {
            pass.observe(offset, keep < partial)?;
        }
        if !pass.charge((buf.len() - keep) as u64)? {
            return Ok(keep);
        }
        let digest = self.chunks[(offset / CHUNK) as usize];
        let suffix = &buf[keep..];
        let mut pos = offset + keep as u64;
        if let Some(rate) = args.bytes_per_second {
            // Never accumulate credit while verifying old chunks or waiting
            // for storage. Bound a single write to 100 ms or 64 KiB of credit.
            let burst = (rate.get() / 10).clamp(1, 64 << 10) as usize;
            for bytes in suffix.chunks(burst) {
                let ns = (bytes.len() as u64 * 1_000_000_000).div_ceil(rate.get());
                std::thread::sleep(std::time::Duration::from_nanos(ns));
                self.payload.write_all_at(bytes, pos)?;
                pos += bytes.len() as u64;
            }
        } else {
            self.payload.write_all_at(suffix, pos)?;
        }
        self.payload.sync_data()?;
        self.check(offset, buf, &digest)?;
        Ok(keep)
    }

    fn ranges(
        &self,
        plan: &Plan,
        args: &Args,
        present: u64,
        mut pass: CopyPass<'_>,
        buf: &mut [u8],
    ) -> Result<Ranges> {
        let mut reused = 0;
        let mut verified = 0;
        let mut repaired = 0;
        let mut tail = 0;
        let mut first_damaged_chunk = None;
        // Growth and intact chunks are implicit given the authenticated
        // manifest, staged length and ordered damaged offsets. Never hash
        // just the displayed page or mutable free-space measurements.
        let mut review = (args.repair
            && (args.dry_run || args.expect_repair.is_some())
            && !matches!(pass, CopyPass::Write { .. }))
        .then(|| {
            let mut hash = Sha256::new();
            hash.update(b"bay.transfer.repair.v1");
            hash.update(plan.binding);
            hash.update(present.to_be_bytes());
            hash.update([u8::from(args.stage_only)]);
            hash.update(
                args.bytes_per_second
                    .map_or(0, NonZeroU64::get)
                    .to_be_bytes(),
            );
            for chunk in &self.chunks {
                hash.update(chunk);
            }
            hash
        });
        let mut gaps = Gaps {
            after: args.after_chunk.map_or(0, NonZeroU64::get),
            ..Gaps::default()
        };
        let mut remaining = if let Some(limit) = args.through_chunk {
            limit.get().saturating_sub(present / CHUNK)
        } else {
            args.max_chunks.map_or(u64::MAX, NonZeroU64::get)
        };
        let end = if matches!(pass, CopyPass::AdmitRepair(_)) {
            present
        } else {
            plan.size
        };
        while verified < end {
            let n = CHUNK.min(plan.size - verified);
            let bytes = &mut buf[..n as usize];
            let before = repaired;
            if verified + n <= present {
                match self.check(verified, bytes, &self.chunks[(verified / CHUNK) as usize]) {
                    Ok(()) => {
                        pass.observe(verified, false)?;
                        reused += n;
                    }
                    Err(Error::Chunk) if args.repair => {
                        pass.observe(verified, true)?;
                        self.fetch(&plan.source, verified, 0, bytes, args, &mut pass)?;
                        repaired += n;
                        first_damaged_chunk.get_or_insert(verified / CHUNK + 1);
                        if args.dry_run {
                            gaps.record(verified / CHUNK + 1);
                        }
                    }
                    Err(err) => return Err(err),
                }
            } else if remaining > 0 {
                let partial = present.saturating_sub(verified) as usize;
                let kept =
                    self.fetch(&plan.source, verified, partial, bytes, args, &mut pass)? as u64;
                if args.dry_run {
                    gaps.record(verified / CHUNK + 1);
                }
                tail += kept;
                repaired += partial as u64 - kept;
                if kept < partial as u64 {
                    first_damaged_chunk.get_or_insert(verified / CHUNK + 1);
                }
                remaining -= 1;
            } else {
                break;
            }
            if repaired != before {
                if let Some(hash) = &mut review {
                    hash.update(verified.to_be_bytes());
                }
            }
            verified += n;
        }
        let repair_id = review.map(|hash| format!("{:x}", hash.finalize()));
        if repair_id.is_some() && args.expect_repair.is_some() && repair_id != args.expect_repair {
            return Err(Error::RepairChanged);
        }
        Ok(Ranges {
            end: verified,
            reused,
            repaired,
            tail,
            first_damaged_chunk,
            repair_id,
            gaps,
        })
    }

    fn copy(&mut self, plan: &Plan, args: &Args, present: u64) -> Result<Progress> {
        let growth = plan.size.checked_sub(present).ok_or(Error::Chunk)?;
        let mut buf = vec![0; CHUNK.min(plan.size) as usize];
        // A rewrite can allocate fresh blocks on sparse or shared staging.
        // Do not assume existing logical length pays for damaged bytes.
        let mut damage = Vec::new();
        let remaining = if args.repair && (present != 0 || args.expect_repair.is_some()) {
            let before = self.payload.metadata()?;
            if before.len() != present {
                return Err(Error::Transfer);
            }
            let admitted = self.ranges(
                plan,
                args,
                present,
                CopyPass::AdmitRepair(&mut damage),
                &mut buf,
            )?;
            self.check_name(&before, plan)?;
            growth + admitted.repaired
        } else {
            growth
        };
        plan.out.check_space(remaining)?;
        let pass = CopyPass::Write {
            remaining,
            damage: &damage,
        };
        let ranges = self.ranges(plan, args, present, pass, &mut buf)?;
        self.payload.sync_all()?;
        if self.payload.metadata()?.len() != ranges.end {
            return Err(Error::Chunk);
        }
        let mut status = Progress::new(plan.id, plan.size, ranges.reused, ranges.end);
        status.repaired_bytes = ranges.repaired;
        status.reused_tail_bytes = ranges.tail;
        status.copied_bytes -= ranges.tail;
        status.reused_bytes += ranges.tail;
        Ok(status)
    }

    // A fresh reader may see a previous process's writes in the page cache,
    // or a publication rename that has not reached both directories yet.
    fn observe(&mut self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<Progress> {
        if self.published {
            let parent = self.publication_parent(plan)?;
            sync_publication(&parent, &self.dir, plan.id)?;
        } else {
            self.payload.sync_all()?;
        }
        self.inspect(plan, args, key)
    }

    fn inspect(&mut self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<Progress> {
        let meta = self.payload.metadata()?;
        let present = meta.len();
        if present > plan.size || (self.published && present != plan.size) {
            return Err(Error::Transfer);
        }
        let verified = if present == plan.size {
            self.verify_complete(plan, args, key)?;
            if !self.published {
                plan.out.require_new()?;
            }
            present
        } else {
            // Torn tails are not a complete authenticated object. Re-read
            // their source chunk only on Resume, never charge them as reuse.
            let end = present / CHUNK * CHUNK;
            if end > 0 {
                let mut bytes = vec![0; CHUNK as usize];
                for index in 0..end / CHUNK {
                    self.check(index * CHUNK, &mut bytes, &self.chunks[index as usize])?;
                }
            }
            self.recheck(plan, args, key)?;
            plan.out.require_new()?;
            self.check_name(&meta, plan)?;
            end
        };
        let mut status = Progress::new(plan.id, plan.size, verified, verified);
        if !self.published && verified == plan.size {
            status.phase = "staged";
        }
        Ok(status)
    }

    fn verify_complete(&mut self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<()> {
        let before = self.payload.metadata()?;
        self.payload.rewind()?;
        if before.len() != plan.size
            || manifest::scan(&self.payload, key, plan.size, None)? != self.chunks
        {
            return Err(Error::Transfer);
        }
        self.recheck(plan, args, key)?;
        self.check_name(&before, plan)
    }

    fn check_name(&self, before: &Metadata, plan: &Plan) -> Result<()> {
        let path = if self.published {
            plan.out.path()
        } else if self.cancelled {
            Path::new(CANCELLED)
        } else {
            Path::new(PAYLOAD)
        };
        let named = member(&self.dir, path, OFlags::RDONLY)?.metadata()?;
        if named.ino() != before.ino()
            || named.len() != before.len()
            || named.ctime() != before.ctime()
            || named.ctime_nsec() != before.ctime_nsec()
        {
            return Err(Error::Transfer);
        }
        Ok(())
    }

    fn publication_metadata(&self, plan: &Plan, args: &Args) -> Result<Metadata> {
        let meta = self.payload.metadata()?;
        if args.publish_only && !self.published && meta.len() != plan.size {
            return Err(Error::NotStaged);
        }
        Ok(meta)
    }

    fn publish_verified(self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<Progress> {
        self.publication_metadata(plan, args)?;
        plan.out.check_space(0)?;
        // A previous invocation may have died before the final data sync.
        // The read-only payload handle cannot append or repair a single byte.
        self.payload.sync_all()?;
        self.finish(plan, args, key)?;
        Ok(Progress::new(plan.id, plan.size, plan.size, plan.size))
    }

    fn publish_step(
        mut self,
        plan: &Plan,
        args: &Args,
        key: &[u8; 32],
        present: u64,
    ) -> Result<Progress> {
        let mut progress = self.copy(plan, args, present)?;
        if progress.missing_bytes == 0 && !args.stage_only {
            self.finish(plan, args, key)?;
        } else {
            // A paced write can outlive an earlier verified range or a path
            // binding. Acknowledge only the state a reconnect would observe.
            let observed = self.inspect(plan, args, key)?;
            if observed.verified_bytes != progress.verified_bytes {
                return Err(Error::Transfer);
            }
            progress.phase = observed.phase;
        }
        Ok(progress)
    }

    fn finish(mut self, plan: &Plan, args: &Args, key: &[u8; 32]) -> Result<()> {
        self.verify_complete(plan, args, key)?;
        let parent = self.publication_parent(plan)?;
        sys::renameat_with(
            &self.dir,
            PAYLOAD,
            &parent,
            plan.out.path().file_name().ok_or(Error::Output)?,
            RenameFlags::NOREPLACE,
        )?;
        self.published = true;
        // Rename changes ctime, so metadata cannot prove the first published
        // generation still contains the bytes authenticated before rename.
        sync_publication(&parent, &self.dir, plan.id)?;
        self.verify_complete(plan, args, key)
            .map_err(|_| Error::TransferPublished(plan.id))
    }

    fn publication_parent(&self, plan: &Plan) -> Result<File> {
        let parent = File::from(sys::openat(
            &self.dir,
            "..",
            OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        plan.out.check_parent(&parent)?;
        Ok(parent)
    }
}

// A retry may have arrived just after rename, before either fsync.
fn sync_publication(parent: &File, journal: &File, id: Uuid) -> Result<()> {
    let installed = parent.sync_all();
    let removed = journal.sync_all();
    installed
        .and(removed)
        .map_err(|_| Error::TransferPublished(id))
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Outcome {
    Progress(Progress),
    Journal {
        transfer_id: Uuid,
        journal_id: String,
    },
    CancelPreview {
        phase: &'static str,
        cancel_id: String,
        transfer_id: Uuid,
        total_bytes: u64,
        staged_bytes: u64,
        allocated_bytes: u64,
        already_retired: bool,
    },
    RepairPreview {
        phase: &'static str,
        repair_id: String,
        would_publish: bool,
        transfer_id: Uuid,
        total_bytes: u64,
        staged_bytes: u64,
        chunk_bytes: u64,
        intact_chunks: u64,
        intact_bytes: u64,
        damaged_chunks: u64,
        first_damaged_chunk: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        after_chunk: Option<NonZeroU64>,
        missing_chunk_ranges: Vec<[u64; 2]>,
        omitted_ranges: u64,
        missing_chunks: u64,
        missing_bytes: u64,
        reusable_bytes: u64,
        repair_bytes: u64,
        remaining_growth_bytes: u64,
        invocation_bytes: u64,
        minimum_write_ms: Option<u64>,
        available_bytes: u64,
        reserve_bytes: u64,
        shortfall_bytes: u64,
    },
    ResumePreview {
        phase: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        resume_id: Option<String>,
        current: Progress,
        invocation_bytes: u64,
        remaining_growth_bytes: u64,
        minimum_write_ms: Option<u64>,
        available_bytes: u64,
        reserve_bytes: u64,
        shortfall_bytes: u64,
        would_publish: bool,
    },
    Preview {
        phase: &'static str,
        would_publish: bool,
        backup_sha256: String,
        total_bytes: u64,
        total_chunks: u64,
        invocation_bytes: u64,
        manifest_bytes: u64,
        minimum_write_ms: Option<u64>,
        #[serde(flatten)]
        space: JournalSpace,
        same_filesystem: bool,
    },
}

fn pacing(args: &Args, bytes: u64) -> Result<Option<u64>> {
    args.bytes_per_second
        .map(|rate| (u128::from(bytes) * 1000).div_ceil(u128::from(rate.get())))
        .map(u64::try_from)
        .transpose()
        .map_err(|_| Error::StreamLimit)
}

fn preview_repair(
    mut stage: Stage,
    plan: &Plan<'_>,
    args: &Args,
    key: &[u8; 32],
) -> Result<Outcome> {
    if stage.published {
        return stage.observe(plan, args, key).map(Outcome::Progress);
    }
    stage.payload.sync_all()?;
    let before = stage.payload.metadata()?;
    let staged_bytes = before.len();
    let remaining_growth_bytes = plan.size.checked_sub(staged_bytes).ok_or(Error::Chunk)?;
    let mut buf = vec![0; CHUNK.min(plan.size) as usize];
    let ranges = stage.ranges(plan, args, staged_bytes, CopyPass::Preview, &mut buf)?;
    stage.recheck(plan, args, key)?;
    stage.check_name(&before, plan)?;
    plan.out.require_new()?;
    let available_bytes = storage::available(plan.out.path().parent().ok_or(Error::Output)?)?;
    let invocation_bytes = remaining_growth_bytes + ranges.repaired;
    // Only the last range can be short. An intact torn prefix saves
    // writes but does not count toward a complete authenticated chunk.
    let intact_chunks = ranges.reused.div_ceil(CHUNK);
    Ok(Outcome::RepairPreview {
        phase: "repair_preview",
        repair_id: ranges.repair_id.ok_or(Error::RepairChanged)?,
        would_publish: !args.stage_only,
        transfer_id: plan.id,
        total_bytes: plan.size,
        staged_bytes,
        chunk_bytes: CHUNK,
        intact_chunks,
        intact_bytes: ranges.reused,
        damaged_chunks: ranges.repaired.div_ceil(CHUNK),
        first_damaged_chunk: ranges.first_damaged_chunk,
        after_chunk: args.after_chunk,
        missing_chunk_ranges: ranges.gaps.ranges,
        omitted_ranges: ranges.gaps.omitted,
        missing_chunks: plan.size.div_ceil(CHUNK) - intact_chunks,
        missing_bytes: plan.size - ranges.reused,
        reusable_bytes: ranges.reused + ranges.tail,
        repair_bytes: ranges.repaired,
        remaining_growth_bytes,
        invocation_bytes,
        minimum_write_ms: pacing(args, invocation_bytes)?,
        available_bytes,
        reserve_bytes: storage::RESERVE,
        shortfall_bytes: storage::shortfall(available_bytes, invocation_bytes)?,
    })
}

fn preview_resume(plan: &Plan<'_>, args: &Args, key: &[u8; 32]) -> Result<Outcome> {
    let mut stage = Stage::resume(plan, key, true)?;
    if args.expect_resume.is_some() && (stage.published || stage.cancelled) {
        return Err(Error::ResumeChanged);
    }
    if args.expect_repair.is_some() && (stage.published || stage.cancelled) {
        return Err(Error::RepairChanged);
    }
    // Never route a cancellation preview through retire: an interrupted
    // retirement may still own all its bytes, even after the rename.
    if args.cancel {
        if stage.published {
            return stage.observe(plan, args, key).map(Outcome::Progress);
        }
        let (before, cancel_id) = stage.cancel_review(plan, args, key)?;
        return Ok(Outcome::CancelPreview {
            phase: "cancel_preview",
            cancel_id,
            transfer_id: plan.id,
            total_bytes: plan.size,
            staged_bytes: before.len(),
            allocated_bytes: before.blocks().checked_mul(512).ok_or(Error::Output)?,
            already_retired: stage.cancelled,
        });
    }
    if stage.cancelled {
        return stage.retire(plan, args, key).map(Outcome::Progress);
    }
    if args.repair {
        return preview_repair(stage, plan, args, key);
    }
    let before = stage.publication_metadata(plan, args)?;
    let current = stage.observe(plan, args, key)?;
    stage.check_name(&before, plan)?;
    let present = before.len();
    let admitted = !stage.published
        && args
            .through_chunk
            .is_none_or(|limit| required_chunk(present, plan.size) <= limit.get());
    let ceiling = args
        .through_chunk
        .map(NonZeroU64::get)
        .or_else(|| {
            args.max_chunks
                .map(|n| current.verified_chunks.saturating_add(n.get()))
        })
        .unwrap_or(u64::MAX);
    let end = if admitted {
        plan.size.min(ceiling.saturating_mul(CHUNK))
    } else {
        present
    };
    // Authenticate exactly the source ranges the proposed step would use.
    // A torn suffix reduces the write estimate only after matching its source.
    if end > present {
        let mut offset = current.verified_bytes;
        let mut buf = vec![0; CHUNK.min(end - offset) as usize];
        while offset < end {
            let len = CHUNK.min(end - offset);
            stage.authenticate(
                &plan.source,
                offset,
                present.saturating_sub(offset) as usize,
                &mut buf[..len as usize],
                args,
            )?;
            offset += len;
        }
    }
    stage.recheck(plan, args, key)?;
    stage.check_name(&before, plan)?;
    if !stage.published {
        plan.out.require_new()?;
    }
    let available_bytes = storage::available(plan.out.path().parent().ok_or(Error::Output)?)?;
    let remaining_growth_bytes = plan.size - present;
    let invocation_bytes = end - present;
    Ok(Outcome::ResumePreview {
        phase: "resume_preview",
        resume_id: (!stage.published)
            .then(|| stage.resume_review(plan, args, &before, args.expect_resume.as_deref()))
            .transpose()?,
        current,
        invocation_bytes,
        remaining_growth_bytes,
        minimum_write_ms: pacing(args, invocation_bytes)?,
        available_bytes,
        reserve_bytes: storage::RESERVE,
        shortfall_bytes: if admitted {
            storage::shortfall(available_bytes, remaining_growth_bytes)?
        } else {
            0
        },
        would_publish: !args.stage_only && admitted && end == plan.size,
    })
}

fn preview(plan: Plan<'_>, args: &Args, key: &[u8; 32]) -> Result<Outcome> {
    // Verify in one streaming pass. Without a journal there is no need to
    // allocate or compute an extra digest per chunk.
    let mut wire = crate::Wire {
        file: plan.source.try_clone()?,
        hash: Sha256::new(),
    };
    if crate::verify_stream(&mut wire, key)?
        .destination_owner
        .is_some()
    {
        return Err(Error::MoveImport);
    }
    let backup_sha256 = format!("{:x}", wire.hash.finalize());
    if args
        .sha256
        .as_ref()
        .is_some_and(|pin| pin != &backup_sha256)
    {
        return Err(Error::WrongDigest);
    }
    plan.recheck(args)?;
    plan.out.require_new()?;
    let parent = plan.out.path().parent().ok_or(Error::Output)?;
    let total_chunks = plan.size.div_ceil(CHUNK);
    let manifest_bytes = manifest::sealed_bytes(plan.size);
    let limit = args.max_chunks.or(args.through_chunk);
    let invocation_bytes =
        limit.map_or(plan.size, |n| plan.size.min(n.get().saturating_mul(CHUNK)));
    let minimum_write_ms = pacing(args, invocation_bytes)?;
    Ok(Outcome::Preview {
        phase: "preview",
        backup_sha256,
        would_publish: !args.stage_only && invocation_bytes == plan.size,
        total_bytes: plan.size,
        total_chunks,
        invocation_bytes,
        manifest_bytes,
        minimum_write_ms,
        space: JournalSpace::inspect(&plan)?,
        same_filesystem: plan.source.metadata()?.dev() == parent.metadata()?.dev(),
    })
}

pub(super) fn report(root: &Path, args: &Args) -> Result<()> {
    let outcome = transfer(root, args)?;
    crate::report(&outcome).map_err(|err| match outcome {
        Outcome::Progress(progress) if !args.dry_run => Error::TransferReply(progress.transfer_id),
        _ => err,
    })
}

pub(super) fn transfer(root: &Path, args: &Args) -> Result<Outcome> {
    let key = storage::key(&args.key)?;
    let plan = Plan::new(root, args)?;
    if args.journal_id {
        let journal_id = hex::encode(Stage::review_identity(&plan, args, &key)?);
        return Ok(Outcome::Journal {
            transfer_id: plan.id,
            journal_id,
        });
    }
    if args.dry_run {
        if args.resume.is_some() {
            return preview_resume(&plan, args, &key);
        }
        return preview(plan, args, &key);
    }
    copy(root, args, &key, plan, None).map(Outcome::Progress)
}

fn copy(
    root: &Path,
    args: &Args,
    key: &[u8; 32],
    plan: Plan<'_>,
    journal: Option<&Hash>,
) -> Result<Progress> {
    let observe = args.inspect || (args.begin.is_some() && plan.stage.try_exists()?);
    let mut stage = if args.resume.is_some() || observe {
        Stage::resume(&plan, key, observe || args.publish_only)?
    } else {
        Stage::begin(root, args, &plan, key)?
    };
    if journal.is_some_and(|pin| *pin != stage.identity(&plan)) {
        return Err(Error::ResumeChanged);
    }
    let reviewed = args
        .expect_resume
        .as_deref()
        .map(|pin| stage.admit_resume(&plan, args, key, Some(pin)))
        .transpose()?;
    if args.expect_repair.is_some() && (stage.published || stage.cancelled) {
        return Err(Error::RepairChanged);
    }
    if stage.cancelled || (args.cancel && !stage.published) {
        return stage.retire(&plan, args, key);
    }
    if observe || args.cancel || stage.published {
        return stage.observe(&plan, args, key);
    }
    if args.publish_only {
        return stage.publish_verified(&plan, args, key);
    }
    let present = match reviewed {
        Some(len) => len,
        None => stage.payload.metadata()?.len(),
    };
    // An earlier call may have reached the ceiling or left a torn suffix
    // beyond it. Recheck the durable prefix without truncating or publishing.
    if args
        .through_chunk
        .is_some_and(|limit| required_chunk(present, plan.size) > limit.get())
    {
        return stage.observe(&plan, args, key);
    }
    stage.publish_step(&plan, args, key, present)
}

#[cfg(test)]
mod tests {
    use super::{CHUNK, required_chunk};

    #[test]
    fn additional_damage_cannot_exceed_admitted_writes() -> crate::Result<()> {
        use super::CopyPass;
        let mut pass = CopyPass::Write {
            remaining: CHUNK + 17,
            damage: &[],
        };
        assert!(pass.charge(CHUNK)?);
        assert!(matches!(pass.charge(18), Err(crate::Error::Space)));
        assert!(pass.charge(17)?);
        assert!(matches!(pass.charge(1), Err(crate::Error::Space)));
        assert!(!CopyPass::AdmitRepair(&mut Vec::new()).charge(CHUNK)?);
        assert!(!CopyPass::Preview.charge(CHUNK)?);
        Ok(())
    }

    #[test]
    fn moved_damage_cannot_spend_another_chunks_repair_budget() -> crate::Result<()> {
        use super::{Binding, CopyPass, Plan, Stage, TransferObserver};
        use sha2::{Digest, Sha256};
        use std::fs::{File, Permissions};
        use std::os::unix::fs::{FileExt, PermissionsExt};

        let lab = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let mut args = TransferObserver::new(Binding {
            key: lab.path().join("key"),
            archive: lab.path().join("archive"),
            out: lab.path().join("out"),
            resume: uuid::Uuid::new_v4(),
            sha256: None,
        })
        .0;
        args.inspect = false;
        args.repair = true;
        let total = 2 * CHUNK;
        File::create(&args.archive)?.set_len(total)?;
        let registry = lab.path().join("registry");
        let plan = Plan::new(&registry, &args)?;
        let mut buf = vec![0; CHUNK as usize];
        let stage = Stage {
            dir: File::open(lab.path())?,
            payload: tempfile::tempfile_in(lab.path())?,
            manifest: plan.source.metadata()?,
            chunks: vec![Sha256::digest(&buf).into(); 2],
            published: false,
            cancelled: false,
        };
        for (old, new, present) in [
            (Some(CHUNK), 0, total),
            (Some(0), CHUNK, total),
            (None, CHUNK, CHUNK + 17),
        ] {
            stage.payload.set_len(0)?;
            stage.payload.set_len(present)?;
            if let Some(offset) = old {
                stage.payload.write_all_at(b"x", offset)?;
            }
            let mut damage = Vec::new();
            let budget = stage.ranges(
                &plan,
                &args,
                present,
                CopyPass::AdmitRepair(&mut damage),
                &mut buf,
            )?;
            if let Some(offset) = old {
                stage.payload.write_all_at(b"\0", offset)?;
            }
            stage.payload.write_all_at(b"x", new)?;
            let pass = CopyPass::Write {
                remaining: budget.repaired + total - present,
                damage: &damage,
            };
            assert!(matches!(
                stage.ranges(&plan, &args, present, pass, &mut buf),
                Err(crate::Error::RepairChanged)
            ));
            let mut byte = [0];
            stage.payload.read_exact_at(&mut byte, new)?;
            assert_eq!(byte, *b"x");
            assert_eq!(stage.payload.metadata()?.len(), present);
        }
        Ok(())
    }

    #[test]
    fn fragmented_repair_preserves_the_final_visible_boundary() {
        let mut gaps = super::Gaps::default();
        for chunk in (1..=63).step_by(2) {
            gaps.record(chunk);
        }
        for chunk in [64, 65, 67, 68, 69, 72] {
            gaps.record(chunk);
        }
        assert_eq!(gaps.ranges.len(), 32);
        assert_eq!(gaps.ranges[31], [63, 65]);
        assert_eq!(gaps.omitted, 2);
        let mut next = super::Gaps {
            after: gaps.ranges.last().unwrap()[1],
            ..Default::default()
        };
        for chunk in (1..=63).step_by(2).chain([64, 65, 67, 68, 69, 72]) {
            next.record(chunk);
        }
        assert_eq!(next.ranges, [[67, 69], [72, 72]]);
        assert_eq!(next.omitted, 0);
    }

    #[test]
    fn transfer_sync_failure_reports_the_existing_publication() -> crate::Result<()> {
        use rustix::fs::{Mode, OFlags, open};
        use std::fs::File;
        let lab = tempfile::tempdir()?;
        let dest = lab.path().join("copy");
        let journal = lab.path().join("journal");
        std::fs::create_dir(&journal)?;
        let payload = journal.join("payload");
        std::fs::write(&payload, b"sealed")?;
        std::fs::rename(&payload, &dest)?;
        let id = uuid::Uuid::new_v4();
        let parent = File::open(lab.path())?;
        let dir = File::open(&journal)?;
        let bad = File::from(open(&journal, OFlags::PATH, Mode::empty())?);
        assert!(
            matches!(super::sync_publication(&parent,&bad,id),Err(crate::Error::TransferPublished(reported)) if reported==id)
        );
        super::sync_publication(&parent, &dir, id)?;
        assert_eq!(std::fs::read(dest)?, b"sealed");
        Ok(())
    }

    #[test]
    fn begin_requires_payload_manifest_directory_and_spare_inodes() -> crate::Result<()> {
        use super::JournalSpace;
        let one_short = JournalSpace::estimate(0, u64::MAX, Some(6))?;
        assert_eq!(one_short.shortfall_inodes, Some(1));
        assert!(matches!(
            one_short.admit(),
            Err(crate::Error::JournalInodes)
        ));
        JournalSpace::estimate(0, u64::MAX, Some(7))?.admit()?;
        let dynamic = JournalSpace::estimate(0, u64::MAX, None)?;
        assert_eq!(dynamic.shortfall_inodes, None);
        dynamic.admit()?;
        assert!(matches!(
            JournalSpace::estimate(1, 0, None)?.admit(),
            Err(crate::Error::Space)
        ));
        Ok(())
    }

    #[test]
    fn whole_copy_admission_includes_the_journal_even_for_a_bounded_step() -> crate::Result<()> {
        use crate::storage::{RESERVE, shortfall};
        let size = 1 << 30;
        let payload_only = size + RESERVE;
        let journal = super::manifest::sealed_bytes(size);
        let available = payload_only + (16 << 10);
        assert_eq!(shortfall(available, size)?, 0);
        assert!(shortfall(available, size + journal)? > 16 << 10);
        assert_eq!(shortfall(payload_only + journal, size + journal)?, 0);
        assert_eq!(shortfall(payload_only + journal - 1, size + journal)?, 1);
        Ok(())
    }

    #[test]
    fn publication_requires_the_last_chunk_not_an_extra_one() {
        assert_eq!(required_chunk(CHUNK, CHUNK), 1);
        assert_eq!(required_chunk(CHUNK, CHUNK + 1), 2);
        assert_eq!(required_chunk(CHUNK + 1, CHUNK + 1), 2);
        assert_eq!(required_chunk(2 * CHUNK, 2 * CHUNK), 2);
    }
}
