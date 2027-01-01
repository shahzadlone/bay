#[macro_use]
mod error;
mod actions;
mod adapter;
mod backup_set;
mod bounded_map;
mod brand;
mod clients;
mod config;
mod dashboard;
mod followers;
mod fork;
mod git;
mod group;
mod herdr;
mod image;
mod join;
mod kit;
mod machine;
mod migration;
mod mux;
mod opening;
mod operator;
mod portable;
mod qemu;
mod recipe;
mod resource_view;
mod resources;
mod runtime;
mod scope;
mod sealed;
mod store;
mod task;
mod terminal;
mod tmux;
mod tools;
mod trash;
mod trial;
mod upgrade;
mod vault;
mod wip;
mod workspace;
mod zellij;
use error::{Error, Result};
use std::{
    env,
    io::{self, IsTerminal},
    path::Path,
    process::ExitCode,
};
use uuid::Uuid;

const HELP: &str = "Bay · Rust Linux preview
  bay init | owner                       create or inspect a private registry
  bay init --encrypted                   require unlocked NAME.bay-vault registry
  bay registry storage                   inspect active storage requirement
  bay registry defaults                  inspect private defaults copies and approved references
  bay registry backfill -n               review missing workspace markers
  bay group create NAME MEMBER... -n     review a named selection of local Bays
  bay group update GROUP MEMBER... -n    review complete replacement membership
  bay group remove GROUP -n              forget only the selection; --confirm PLAN
  bay group list | show GROUP            inspect identities and dependencies
  bay group memberships UUID             list selections retaining this workspace ID
  bay group check GROUP                  verify stopped Draft files, history and image pins
  bay group check GROUP --min-remaining S require a saved service window per member (0–86400 s)
  bay group check GROUP --require-model  also require model access per member for the same window
  bay group git GROUP                    local dirty and tracking counts for members only
  bay group git UUID --revision N        pin membership by UUID, never name
  bay group show UUID --revision N       also for check, profiles, managed, tools, exports, observations, writers, backup and compare
  bay group defaults GROUP [--revision N]  review registry defaults drift per stopped Bay
  bay group profiles GROUP [--revision N]  count approved profile updates per stopped Bay
  bay group managed GROUP [--revision N]   check private managed copies in selected Bays
  bay group deadlines GROUP --expires-within SECONDS [--revision N] [--operation OP]   count saved grant expiries
  bay group tools GROUP [--revision N]   check staged tools; use UUID for pinned selection
  bay group bundle GROUP [--revision N] --out DIR {-n | --confirm PLAN}   copy shared executables once
  bay group exports GROUP --max-age-seconds N   compare historical export receipts, not archives
  bay group observations GROUP --max-age-ms MS [--at SEQUENCE | --at-ms UNIX_MS] [--defra]
  bay group observations GROUP --max-age-ms MS --sample git|recovery|profiles|barrier
  bay group writers GROUP [--closure]    inspect direct overlaps or count all reachable registered writers
  bay group backup GROUP --key KEY --out NEW_ARCHIVE [--skip-tool-check] -n
  bay group compare GROUP --key KEY --sha256 DIGEST ARCHIVE [--backup-set]   check current Drafts against a group kit
  bay group fork --key KEY --sha256 DIGEST --out NEW_REGISTRY ARCHIVE [--defer-images] [-n | --confirm PLAN]
  bay group receipt --plan-id PLAN --sha256 DIGEST [--compare ARCHIVE --key KEY]
  bay transfer --key KEY --out NEW_ARCHIVE [--sha256 DIGEST] [--dry-run | --begin ID | --resume ID [--dry-run | --inspect | --repair [-n [--after-chunk N]] | --cancel [-n] | --publish-only [-n]]] [--stage-only] [--max-chunks N | --through-chunk N] [--bytes-per-second N] ARCHIVE
  bay transfer --key KEY --out NEW_ARCHIVE --resume ID [--journal-id] [--expect-journal DIGEST] ARCHIVE
  bay transfer --key KEY --out NEW_ARCHIVE --resume ID --expect-resume DIGEST [same copy options] ARCHIVE
  bay transfer --resume ID --repair [--expect-repair DIGEST]   pin the entire preview across pages or execution
  bay trash put NAME                     quarantine a stopped Bay
  bay trash list                         inspect retained data
  bay trash restore | purge UUID         preview recovery or permanent removal; --confirm PLAN
  bay trash recover UUID -n              review legacy quarantine with unfinished work
  bay trash revoke UUID -n               review withdrawal of an orphaned route approval
  bay trash unschedule UUID -n           review disabling legacy recurring Git uploads
  bay enroll NAME --from DIR --quiesced [--live | --allow-exchange] [-n [--inventory] | --confirm REVIEW | --yes]
  bay enroll NAME --from DIR --quiesced --entry shell --cwd project:/SUBDIR
  bay enroll NAME --empty --barrier container|gvisor --oci sha256:HEX
  bay enroll NAME --empty [--bind DIR] [--barrier process] [--network off|restricted|balanced]
  bay enroll NAME --empty --pi-binary FILE --entry pi [-- pi OPTIONS]
  bay                                    open from a binding or offer creation
  bay -i | --interactive [--id ID] [--plain]  browse workspaces; --plain is read-only
  bay -i [--id ID] --herdr-socket PATH --herdr-workspace w1   opt in to Herdr actions
  bay -i [--id ID] --tmux-socket PATH --tmux-session '$0' [--mux-bin PATH]
  bay -i [--id ID] --zellij-socket PATH [--mux-bin PATH]
  bay list [--json] [--runtime] [--git]  JSON skips runtime checks unless --runtime or --git
  bay list --git-review [--json]        Check locally; list changes, tracking gaps and uncertain observations
  bay list --defaults-review [--json]   compare recorded defaults revisions without applying settings
  bay list --profile-review [--json]    show UUIDs with changed or unavailable approved profiles
  bay list --managed-review [--json]    check private managed copies in stopped Bays, not channel updates
  bay desktop snapshot [--git]           frozen read-only display for registered Rust Bays
  bay desktop watch                      read-only display feed, no automatic Git probes
  bay desktop alerts [--retention] [--wip] [--profiles] [--notify]  local recovery and profile warnings
  bay terminals [NAME_OR_UUID]           inspect a running workspace's terminals
  bay keep-running --confirm COUNTDOWN_UUID [--id ID]   restart one pending idle or empty delay
  bay attach [SHELL_UUID] [--id ID]      choose or directly rejoin a detached extra shell
  bay attach --primary LAUNCH_UUID [--id ID]  rejoin only this detached primary from bay terminals
  bay capacity ID                        inspect VM capacity
  bay status | plan [ID] [--json] [--git] [--conversation]
                                         inspect local Git or stopped OMP/Pi resume metadata
  bay status [ID] --compact [--git] [--json]  one-line indicator or limited status for host clients
  bay status [ID] --tab-label [--short]  name and mode, or mode and short ID without the name
  bay status --id UUID --expect OWNER GENERATION --compact [--git] [--json] | --tab-label [--short]
  bay resources [ID] [--storage | --traffic | --recovery | --shared] [--json]
  bay open | shell | watch [--id ID]     attach; Ctrl-] detaches
  bay --entry NAME [--id ID]             open an approved preset, shell, none or default
  bay open [ID] --entry NAME             use the same binding as bare bay
  bay open --id UUID --expect OWNER GENERATION    review a pinned host terminal launch
  bay herdr remember --socket PATH --workspace w1 (-n | --confirm PLAN)   save a trusted dashboard target
  bay herdr target                       inspect the saved target without contacting Herdr
  bay herdr forget (-n | --confirm PLAN)  remove the saved target, even offline
  bay herdr new|focus|inspect --socket PATH --workspace w1 --id UUID --expect OWNER GENERATION
  bay tmux new|focus|inspect --socket PATH --session '$0' --id UUID --expect OWNER GENERATION [--bin ABSOLUTE_TMUX]
  bay zellij new|focus|inspect --socket PATH --id UUID --expect OWNER GENERATION [--bin ABSOLUTE_ZELLIJ]
  bay start | stop | emergency-stop ID   supervise or end a run
  bay stop [ID] --checkpoint             save once before stopping, even under Manual
  bay stop [ID] [--checkpoint] -n | --dry-run   inspect expiry and terminals without stopping
  bay stop [ID] [--checkpoint] --confirm PLAN   stop the reviewed host run or guest disk
  bay stop [ID] --receipt RUN_UUID             check a completed host run without stopping
  bay stop [ID] --reconcile                   clean up an abandoned host run only; never signal a writer
  bay stop [ID] --notify [--checkpoint]  request a generic desktop completion alert
  bay emergency-stop --all               stop owned terminals, batches and Trials (not VMs)
  bay emergency-stop ID|--all --revoke   also withdraw saved Process routes, even if inactive
  bay exec ID -- COMMAND ...             batch command on stopped workspace
  bay clone --id ID --route NAME --commit FULL_OID -n | --confirm PLAN
  bay clone --id ID --route NAME --recipe SEED.toml -n | --confirm PLAN
  bay clone --id ID --wip SOURCE_UUID --save NUMBER --commit FULL_OID -n | --confirm PLAN
  bay clone --id ID --verify --commit FULL_OID   compare local HEAD offline
  bay adapter                            private framed host stdio (v1)
  bay adapter resources UUID             read-only metrics for one pinned workspace
  bay adapter traffic UUID               broker socket totals only, no route access
  bay adapter terminals UUID             read-only terminal counts, no attachment rights
  bay adapter trials UUID [--recovery]   read-only inventory or recovery states for one parent
  bay adapter group UUID --revision N    read-only reports for a pinned selection
  bay adapter group UUID --revision N --closure   only inventory and writer closure
  bay adapter group UUID --revision N --tools     only inventory and staged tool counts
  bay adapter group UUID --revision N --min-remaining S   only inventory and a fixed readiness window
  bay adapter group UUID --revision N --require-model --min-remaining S   inventory and a fixed model check
  bay adapter history UUID               recent checkpoint events, no labels or contents
  bay adapter history UUID --retention   next save expiry counts only, no checkpoint IDs
  bay adapter history UUID --storage     stopped history costs, no host capacity or IDs
  bay adapter history UUID --savings     costs plus deduplication and compression
  bay adapter wip UUID                   local Git shelf only; no remote check or upload
  bay adapter requirements UUID [--min-remaining SECONDS]
                                          stopped: dependency counts, no service names
  bay adapter requirements UUID --run RUN_UUID [--min-remaining SECONDS]
                                          live: required and unavailable counts
  bay adapter tools UUID                 stopped: staged tool counts, no names or hashes
  bay adapter audit UUID                 broker journal pressure and unresolved counts
  bay adapter peer-pause UUID            verify local pause and retirement without peer contact
  bay adapter profile-updates UUID       stopped approved profile counts only
  bay adapter deadlines UUID             saved grant counts: expired and next hour
  bay adapter status UUID [--git]        read-only compact status; Git opt-in at launch
  bay adapter transfer --resume ID --key KEY --out DEST ARCHIVE    read-only observation pipe
  bay adapter repair-preview --resume ID --key KEY --out DEST ARCHIVE    read-only missing ranges
  bay adapter advance --resume ID --sha256 SHA --key KEY --out DEST [--stage-only] [--through-chunk N | --expect-resume DIGEST] [--bytes-per-second BYTES] ARCHIVE
  bay adapter advance --publish-only --resume ID --sha256 SHA --key KEY --out DEST [--expect-resume DIGEST] ARCHIVE
  bay trial create | list | inspect | exec | import | promote | discard
  bay trial create [--operation UUID] --path INPUT {-n | --confirm PLAN}   pin a new attempt for retry
  bay trial exec UUID [--operation RUN_ID] [--stdin] [--timeout-ms MS] [--output-limit BYTES] -- ARGV...
  bay trial operations UUID [--after RUN_ID] [--limit N]   find run IDs and outcomes
  bay trial receipt UUID RUN_ID           inspect one run without repeating it
  bay trial recover UUID                  settle an abandoned Trial and verify history
  bay trial ancestry WORKSPACE_UUID       read a promotion receipt after Trial discard
  bay trial cancel UUID RUN_ID            request cancellation; check the receipt
  bay trial compare UUID [--sibling UUID] --path FILE [--path FILE ...] [--text]   compare up to eight files
  bay trial import UUID --path FILE [--as FILENAME] {-n | --confirm PLAN [--receipt]}
  bay trial storage UUID [--retired | --staged]  estimate remaining private storage
  bay trial cleanup [UUID {-n | --confirm PLAN}]  find or finish interrupted discards
  bay trial cleanup --staged [UUID {-n | --confirm PLAN}]  recover interrupted staging
  bay wip save [--if-changed]            verified local Git bundle, separate from checkpoints
  bay wip status                         inspect the local Git shelf
  bay wip list [--before NUMBER]          find earlier Git save numbers
  bay wip find [--before NUMBER]          check up to four saves for a usable local bundle
  bay wip inspect NUMBER                  verify one retained local Git save
  bay wip compare [NUMBER]                compare saved Git parent and tree with current work offline
  bay wip publish --account SLOT --label LABEL (-n | --confirm PLAN)   create a private WIP ref
  bay wip schedule --account SLOT --prefix daily- --interval-seconds 300 (-n | --confirm PLAN)
  bay wip tick --policy UUID             run a scheduled check; no timer installed
  bay wip unschedule [--policy UUID | --if-match SHA256]
  bay wip unschedule --account SLOT UUID... {-n | --confirm PLAN}  disable selected upload schedules
  bay checkpoint [--notify] [--save-anyway] [--label TEXT]   save a recovery point
  bay checkpoint [--label TEXT] (-n | --dry-run | --confirm PLAN)   review count losses before saving
  bay checkpoint create --scope workspace|host|paired [--quiesced] [--files-only] [--name TEXT] [-n | --confirm PLAN]
  bay checkpoint create --include-session --key KEY [--scope workspace|paired] [--quiesced] [--sealed REVISION] [-n | --confirm PLAN]
  bay checkpoint browse ID [--host] [--text FILE]   list saved paths or show escaped text
  bay checkpoint browse ID --conversation [--compare-import UUID] [--key KEY] [--adapter omp|pi --cwd project:/PATH]
  bay checkpoint extract ID --out NEW_DIRECTORY [--host | --paired | --receipt] [-n | --expect-source SHA256 | --confirm PLAN]
  bay checkpoint extract ID --verify DIRECTORY [--host | --paired | --receipt] [--expect-source SHA256]
  bay checkpoint list [--point ID | --latest | --cause CAUSE | --protected | --pinned | --automatic | --sessions | --session-issues | --sealed [REVISION]]
  bay checkpoint list --scope workspace|host|paired   match the saved file trees exactly
  bay checkpoint list --limit N [--cursor TOKEN] [FILTER]   inspect 1..100 points; repeat the same filter
  bay checkpoint lookup HISTORY_UUID POINT   retained or expired in that history (index only)
  bay checkpoint changes ID [--path PATH | --text FILE]   saved workspace -> current stopped files
  bay checkpoint diff ID [--parent [--host] | --paired | TO [--host]] [--path PATH | --text FILE]   compare current or saved files
  bay checkpoint receipts [--exchange EXCHANGE_UUID]
  bay checkpoint usage
  bay checkpoint pin ID [-n | --confirm PLAN]    also while running under a host supervisor
  bay checkpoint unpin ID [-n | --confirm PLAN]  stopped only; review possible expiry
  bay checkpoint verify ID|--all [--include-session | --key KEY] [--ancestry] [--adapter omp|pi --cwd project:/PATH]
  bay checkpoint verify --all [--key DEFAULT | --include-session] --point-key POINT=FILE ... [--ancestry]
  bay checkpoint verify --all (--include-session | --key KEY | --point-key POINT=FILE ...) --point-context POINT=pi:project:/PATH ...
  bay checkpoint key --out NEW_FILE [--ancestry] [--adapter omp|pi --cwd project:/PATH] [-n | --confirm PLAN]
  bay checkpoint key recover --from FILE [--adapter omp|pi --cwd project:/PATH] [-n | --confirm PLAN]
  bay checkpoint key rotate --previous FILE --next FILE [-n | --confirm PLAN]
  bay checkpoint reset [--include-session --key KEY --quiesced] [--sealed REVISION] [-n | --confirm PLAN]
    optional full backup check: --backup ARCHIVE --backup-key KEY --backup-sha256 PIN
  bay checkpoint retain N|all [-n | --confirm PLAN]  change rolling count at the next save
  bay checkpoint frequency PRESET [-n | --confirm PLAN]  manual, minimal, balanced or frequent
  bay checkpoint interval MINUTES [-n | --confirm PLAN]  0 disables timed saves; event triggers remain
  bay checkpoint retain|frequency|interval inherit [-n | --confirm PLAN]  remove one local override
  bay checkpoint budget BYTES|10GiB|unlimited [-n | --confirm PLAN]
  bay restore POINT [--path RELATIVE] [-n [--text FILE] | --confirm PLAN]
  bay restore POINT --session-only [--ancestry] [--adapter omp|pi --cwd project:/PATH] [--key KEY] [-n | --confirm PLAN]
  bay restore POINT --include-session [--key KEY] [-n | --confirm PLAN]
  bay restore POINT --new-bay NAME [--key KEY] [-n | --confirm PLAN]
  bay restore --undo RECEIPT [-n [--text FILE] | --confirm PLAN]
  bay entry status | reset | select UUID  changes accept -n or --confirm PLAN
  bay entry list                         list approved presets without arguments
  bay entry list --receipts              stopped: named command outcomes and cold replay policy
  bay entry list --directories           stopped: check named shell and command directories privately
  bay entry list --tools                 stopped: check staged mounts required by each preset
  bay entry list --check                 stopped: compare preset blockers in one report
  bay entry status|reset --entry NAME     inspect a stopped preset or clear its exec claim
  bay entry verify [--expect-id UUID]     check the selected OMP/Pi package without saving
  bay entry inspect UUID                  check one journal without selecting it
  bay entry --preset KIND [--cwd DIR] [--resume-id UUID] VM_ID [-- args...]
  bay policy list | revoke NAME|--account SLOT|--expired|--all
  bay policy required [--min-remaining SECONDS] [--id ID]   check required routes through a deadline
  bay policy required --check [--require-model] [--min-remaining SECONDS] [--id ID]   silent saved grant check
  bay policy runtime                       this run's route counts, not saved approvals
  bay policy runtime --check RUN_UUID [--require-model] [--min-remaining SECONDS]   silent check for this exact run
  bay policy inventory --account SLOT        saved grants and separate WIP schedules
  bay policy inventory --route NAME          exact saved route across registered Bays
  bay policy inventory --boot                distinguish this boot, other boots and legacy grants
  bay policy inventory --expires-within SECONDS [--account SLOT | --route NAME | --operation OP] [--desktop]   saved deadlines (0 = expired)
  bay policy withdraw (--account SLOT | --route NAME | --expired | --other-boot) UUID... {-n | --confirm PLAN}
  bay policy withdraw --expired (--account SLOT | --route NAME | --operation OP) UUID... {-n | --confirm PLAN}
  bay policy audit [--unknown | --capacity | --correlation UUID]  broker decisions or journal space
  bay policy grant-package NAME --url URL --sha256 HEX --ttl TTL {-n | --confirm PLAN}
  bay policy grant-model NAME --model ID (--url URL | --account SLOT) --ttl TTL [-n | --confirm PLAN]
  bay policy grant-git NAME --operation fetch|push (--url URL | --account SLOT) --ttl TTL [-n | --confirm PLAN]
  bay peer channels [--id ID]                 compare channel policies without sending
  bay peer pause [--id ID]                    block new peer exchanges and retire local offers
  bay peer pause-status [--verify] [--id ID]  inspect the block; verify local retirement
  bay peer unpause [--id ID]                  only with approved direction none and no channels
  bay peer note PEER_UUID CHANNEL [--request UUID] < TEXT
  bay peer release|receive PEER_UUID EXCHANGE_ID [-n | --confirm PLAN]
  bay peer cancel|reject PEER_UUID EXCHANGE_ID [-n]   preview with -n; otherwise close immediately
  bay peer cancel|reject -n PEER_UUID EXCHANGE_ID   preview without opening the payload
  bay peer cancel|reject --confirm CLOSE_REVIEW PEER_UUID EXCHANGE_ID   close only as reviewed
  bay peer verdict PEER_UUID CHANNEL TRIAL_UUID OPERATION_UUID [--request UUID]   offer an exit without logs
  bay peer git-review PEER_UUID CHANNEL [--defra] [--request UUID]   offer a historical Git review flag
  bay peer recovery-review PEER_UUID CHANNEL [--defra] [--request UUID]   offer an export review flag
  bay peer profile-review PEER_UUID CHANNEL [--defra] [--request UUID]   offer a profile review flag
  bay peer list PEER_UUID [--pending | --exchange EXCHANGE_ID | --request UUID]
  bay peer pending [--id ID]                  reviews across enabled local peers, plus gaps
  bay peer file PEER_UUID CHANNEL CHECKPOINT [--request UUID]   review one approved saved file
  bay peer reference PEER_UUID CHANNEL CHECKPOINT [--request UUID]   review only its byte count and SHA-256
  bay peer compare SOURCE_UUID EXCHANGE_ID LOCAL_CHECKPOINT   compare without accepting
  bay peer accept-file PEER_UUID EXCHANGE_ID [-n | --confirm PLAN]
  bay peer change PEER_UUID CHANNEL FROM TO [--diff] [--request UUID]  offer one saved change
  bay peer accept-change PEER_UUID EXCHANGE_ID [-n | --confirm PLAN]
  bay peer transform PEER_UUID CHANNEL MODULE [--request UUID] < TEXT    review a pinned Wasm projection
  bay peer identity | answer|accept|receipt PEER_UUID CHANNEL [--request UUID]
  bay peer request PEER_UUID CHANNEL [--resume UUID]   create or recover a manual question
  bay peer requests PEER_UUID CHANNEL [--direct]   pending IDs and deadlines without dialing
  bay peer prepare-poll PEER_UUID CHANNEL  reserve a question without dialing
  bay peer cancel-request PEER_UUID CHANNEL REQUEST_UUID   retire one pending status question locally
  bay peer poll PEER_UUID CHANNEL [--request UUID]  one direct PINC exchange
  bay peer serve-status PEER_UUID CHANNEL  answer one direct question
  bay peer poll-receipt PEER_UUID CHANNEL REQUEST_UUID   recover a local accepted poll before expiry
  bay image add --oci LAYOUT --digest sha256:HEX
  bay mode draft|live --quiesced --key KEY --out BACKUP -n   review where edits land
  bay migrate check [--id ID]            stopped Bay: local blockers and target comparison, no key needed
  bay migrate receipts [GENERATION] [--redacted]   list transitions or recover a receipt; omit paths and pins with --redacted
  bay migrate verify GENERATION --key KEY ARCHIVE  check rollback bytes against one receipt
  bay migrate identify --key KEY ARCHIVE  find the unique transition for a moved backup
  bay migrate --barrier process|container|gvisor [--oci DIGEST] --key KEY --out BACKUP -n
  bay migrate --barrier microvm|fullvm --image HEX --key KEY --out BACKUP -n
  bay migrate ... [--entry shell|none [--cwd project:/DIR]]   replace startup; repeat on confirmation
  bay image add --qemu BOOT_DIR           pin Q35 guest and firmware
  bay image add [--sha256 HEX] TAR       register a VM shell image
  bay enroll --image HEX [--entry shell|none|exec|omp|pi] ID [-- COMMAND ...]
  bay upgrade ID --as NAME [--image HEX] --key KEY --out ARCHIVE -n
  bay upgrade ID --as NAME --key KEY --out ARCHIVE --backup-sha256 HEX -n  older unpinned retirement recovery only
  bay apply [--from current|POINT] [--path FILE] [-n [--diff] | --confirm PLAN]
  bay absorb [--path FILE] [-n [--diff] | --confirm PLAN]
  bay absorb --profile NAME[@SHA256] [--id UUID] [-n | --confirm REVIEW_ID]  adopt the head or one retained revision
  bay absorb --file ID [--id UUID] [-n | --confirm REVIEW_ID]  adopt one published tracked file
  bay absorb --file ID --followers [UUID...] {-n | --confirm REVIEW_ID}  review opted-in managed text recipients
  bay resolve | undo                     review before writing
  bay undo RECEIPT -n --diff [--diff-page N]  inspect 16 paths at a time; Undo covers all
  bay apply|absorb|undo --review PLAN -n [--diff [--diff-page N]]  reopen without renewing
  bay resolve --direction apply|absorb [--use-source FILE] [--keep-destination FILE] [--accept-deletion FILE] -n
  bay resolve suggest                    prepare a private three-way text candidate
  bay exchange enable|disable [-n | --confirm PLAN]
  bay exchange receipts [PLAN_ID]         inspect local Apply, Absorb and Undo outcomes
  bay config explain [--sources | entry | barrier | SECTION.FIELD]  settings and inheritance
  bay config explain --approved [SECTION.FIELD]  approved JSON without loading proposals
  bay config explain --preferences       private editable TOML from the approved lock
  bay config explain --defaults          compare recorded global sections without showing values
  bay config retain-defaults -n | --confirm PLAN  keep exact host defaults for scoped updates
  bay config refresh [-n | --confirm PLAN] review or adopt settings
  bay config recover [-n | --confirm PLAN] settle interrupted settings adoption
  bay kit export --key KEY --sign-key PEM --out FILE [--sealed UUID | --sealed-history [--point ID]] [--include-entries] [--include-tags] [-n | --confirm PLAN]
  bay kit verify FILE --key KEY --signer HEX [--inventory-sha256 PIN] [--check-image] [--check-store] [--bundle DIR] [--records UUID] [--sealed-history UUID [--ancestry] [--point ID]] [--show-profiles] [--show-entries]
  bay kit verify FILE --key KEY --signer HEX [--inventory-sha256 PIN] --entries-toml   private launch settings only
  bay kit verify FILE --key KEY --signer HEX --records UUID --check-installed   compare fresh restore settings and tools
  bay kit restore NAME FILE --key KEY --signer HEX [--inventory-sha256 PIN] [--artifacts DIR | --from-store] [-n | --confirm PLAN]
  bay kit rekey FILE --key OLD --new-key NEW --signer HEX [--inventory-sha256 PIN] --out NEW_FILE [-n | --confirm PLAN]
  bay profile list|diff|publish|resolve|status|refresh
  bay profile revisions --channel NAME [--after DIGEST]  verify retained profile versions
  bay profile diff-tree --channel NAME --mode managed|seed [--to DIR] [--seed FILE]... [--managed FILE]... SOURCE_DIR
  bay profile track --channel NAME --to DEST ABSOLUTE_FILE {-n | --confirm REVIEW_ID}
  bay profile track-tree --channel NAME [--to PREFIX] --file RELATIVE... ABSOLUTE_DIR {-n | --confirm REVIEW_ID}
  bay profile update|untrack --channel NAME {-n | --confirm REVIEW_ID}
  bay profile tracking [--channel NAME]  inspect source grants without reading host files
  bay profile watch --channel NAME [--channel NAME]... [--once [--files] | --desktop]
  bay profile refresh --followers NAME [UUID...] {-n | --confirm REVIEW_ID}
  bay profile status --updates            compare approved pins with published heads without adoption
  bay profile status --files              inspect all approved managed destinations while stopped
  bay profile status --compare NAME@DIGEST  compare one retained revision with this Bay's approved profile
  bay profile status --recovery [NUMBER]  count host-only repair copies or check one target
  bay profile status --recovery --list [--after NUMBER]   inspect a page of preserved edits
  bay profile repair PATH [-n | --confirm PLAN]  restore one approved managed file
  bay operator inventory [--expect SHA256]   compare registry and workspace signing pins
  bay operator inventory --effective UUID [--expect SHA256]   compare roles across a fork
  bay operator start|settings {--public-key PEM | --disable} {-n | --confirm PLAN}
  bay rename NEW_NAME [-n | --confirm PLAN]    keep workspace UUID and history
  bay remap DIR|--clear [-n | --confirm PLAN]  change or remove only the Draft shortcut
  bay default --show                      which Bay would open from here? No launch
  bay default --id DRAFT|--clear {-n | --confirm PLAN}   choose only for opening here
  bay manifest                           inspect stopped portable Draft
  bay recipe [--install FILE {--artifacts DIR | --from-store} [--manifest-sha256 PIN] {-n | --confirm PLAN}]
  bay recipe --bundle NEW_DIRECTORY {-n | --confirm PLAN}
  bay recipe --add TOOL {--from FILE | --from-store} --sha256 PIN {-n | --confirm PLAN}
  bay recipe --replace TOOL {--from FILE | --from-store} --sha256 PIN {-n | --confirm PLAN}
  bay recipe --remove TOOL {-n | --confirm PLAN}  remove one staged tool, keep siblings
  bay tool list
  bay tool verify [--all]
  bay tool prune SHA256 {-n | --confirm PLAN}
  bay tool verify --id NAME_OR_UUID      check staged tools in one stopped Bay
  bay tool verify --bundle DIR --sha256 MANIFEST_PIN   no registry required
  bay tool verify --group-bundle DIR --sha256 INDEX_PIN   verify all member recipes offline
  bay tool restore SHA256 --from FILE {-n | --confirm PLAN}
  bay task task-v1|transform-v1 MODULE --module-sha256 HEX --engine-sha256 HEX < TEXT
  bay sealed list
  bay sealed capture SLOT --from FILE --recipient PUBLIC --age BIN --age-sha256 HEX [--portable] -n
  bay checkpoint create --scope workspace [--sealed REVISION] -n
  bay sealed status --point ID
  bay sealed verify REVISION --identity FILE --age BIN --age-sha256 HEX {-n | --confirm PLAN}
    restored kit only: add --kit-source UUID --slot SLOT --ciphertext-sha256 HEX
    standalone copy: add --export-file ABS --export-source UUID --slot SLOT --ciphertext-sha256 HEX
  bay sealed validate REVISION --identity FILE --age BIN --age-sha256 HEX {-n | --confirm PLAN} < RECORD.json
  bay sealed validate REVISION --record ABS --identity FILE --age BIN --age-sha256 HEX {-n | --confirm PLAN}
  bay sealed export REVISION --out NEW_FILE -n    ciphertext only; separate approval
  bay sealed withdraw REVISION -n         block future local exports, not existing copies
  bay sealed audit [--unknown | --inventory | --budget REVISION]   inspect custody and attempts
  bay sealed audit --correlation UUID     one host decision, no validation answer or replay
  bay observe [--git] [--barrier] [--recovery] [--profiles]   opt into journal v2 / v3 / v4 / v5 respectively
  bay observe --profile-revision SHA256   v6 counts plus one approved profile and its published head
  bay observe --checkpoint HISTORY_UUID POINT   verify and record one retained checkpoint (v7)
  bay observe --restore-receipt UUID   verify one recorded Undo preimage (v8)
  bay observe --policy   record the approved generation and exact lock SHA-256 (v9)
  bay observe --peer-identity   existing peer key fingerprint and settings generation only (v11)
  bay observe --staged EXCHANGE_UUID   sender's local staging proof only, not receipt by a peer
  bay catalog query [--git-review | --recovery-review | --profile-review | --unapplied] [--defra] [--json]   last observations, not live status
  bay catalog query (--at SEQUENCE | --at-ms UNIX_MS) [--id UUID]   historical observations through this point
  bay catalog query --timeline --id UUID [--sample git|barrier|recovery|profiles|checkpoint|restore-receipt|policy|staged|peer-identity]
      [--limit 1..100] [--since TOKEN] [--defra] [--json]
  bay catalog query --latest-sample KIND --id UUID   last whole event containing that sample, not live
      [--at SEQUENCE | --at-ms UNIX_MS | --max-age-ms MS] [--defra] [--json]
  bay catalog anchor [--at SEQUENCE | --at-ms UNIX_MS | --check] [--defra]   save a signed head or compare one from stdin
  bay catalog profile APPROVED_SHA256 --id UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   last observed profile head
  bay catalog identity GENERATION --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   historical peer fingerprint
  bay catalog policy GENERATION --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   last signed lock digest
  bay catalog checkpoint HISTORY_UUID POINT --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   last checkpoint verification
  bay catalog receipt UUID --id WORKSPACE_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   last verified Restore observation
  bay catalog staged EXCHANGE_UUID --id SENDER_UUID [--at SEQUENCE | --at-ms UNIX_MS] [--defra]   last observed staging, not delivery
  bay catalog rebuild --defra [--id UUID] [--limit 1..100] (-n | --confirm PLAN)   preview or submit oldest gaps
  bay catalog rebuild --defra -n --json --by-workspace [--limit 1..100]   separate previews for Bays with gaps
  bay keygen FILE
  bay verify --key KEY [--sha256 DIGEST] [--receipt] ARCHIVE
  bay verify --set LIST --sha256 LIST_PIN --archive-sha256 PIN ARCHIVE [--ancestor MEDIA]...   listed bytes only, not lineage or decryption
    authenticate this list's exact membership only: --membership-only --key KEY (no ancestor media)
    alternatively authenticate direct links: --key KEY --parent-set LIST --parent-set-sha256 PIN --parent-archive MEDIA --parent-sha256 PIN --parent-key KEY
  bay verify --receipt --key NEW --rekeyed-from ORIGINAL --source-key OLD --source-sha256 PIN [--sha256 NEW_PIN] ARCHIVE
  bay rekey --key OLD --new-key NEW --out NEW_ARCHIVE [--sha256 DIGEST] [--receipt] ARCHIVE
  bay export --key KEY --base ARCHIVE [--base-sha256 BASE_PIN] --out DELTA [-n]
  bay combine --key KEY --base ARCHIVE --delta DELTA [--sha256 DELTA_PIN] --out NEW_ARCHIVE [-n | --receipt]
  bay combine --key KEY --base ARCHIVE --delta DELTA --sha256 DELTA_PIN --compare EXISTING_ARCHIVE
  bay fork NAME --key KEY ARCHIVE [--sha256 DIGEST] [--member UUID] [--defer-images] [--budget SIZE|unlimited] [-n | --confirm PLAN]
  bay ancestry [--verify | --receipts | ID --out EMPTY_PRIVATE_DIR [--host | --receipt]] --id NAME
  bay ancestry usage --id NAME            measure inherited saves and Undo outside the local budget
  bay ancestry --scope workspace|host|paired --id NAME   match inherited file coverage
  bay ancestry lookup HISTORY_UUID POINT --id NAME   check retention in the fork's inherited index
  bay ancestry compare ARCHIVE --key KEY --sha256 DIGEST --id NAME
  bay ancestry extract ID --out NEW_DIRECTORY [--host | --paired | --receipt] [-n | --expect-source SHA256 | --confirm PLAN]
  bay ancestry extract ID --verify DIRECTORY [--host | --paired | --receipt] [--expect-source SHA256]
  bay ancestry browse ID [--host] [--text FILE]   inspect inherited files only
  bay ancestry browse ID --conversation [--compare-import UUID] [--key KEY] [--adapter omp|pi --cwd project:/PATH]
  bay ancestry diff ID (--parent [--host] | --paired | TO [--host]) [--path PATH | --text FILE]   compare inherited saves
  bay export --key KEY --out ARCHIVE [--verify] [-n]  --dry-run measures space without publishing
  bay export --compare ARCHIVE --key KEY --sha256 DIGEST [--backup-set]  match stopped files; optionally emit a direct-media list
  bay export --compare DELTA --key KEY --base ARCHIVE --base-sha256 PIN [--sha256 DELTA_PIN]
  bay import [--vm] --key KEY [--sha256 DIGEST] --out NEW_DIR ARCHIVE
  bay export VM_ID [--preserve-guest] --key KEY --out ARCHIVE
  bay import --vm --as NEW_ID --key KEY ARCHIVE
  bay move VM_ID --to OWNER --key KEY --out ARCHIVE
  bay import --vm --handoff --key KEY ARCHIVE
  bay export --all --key KEY --out ARCHIVE
  bay import --vm --fork-prefix PREFIX --key KEY ARCHIVE

Use --id NAME_OR_UUID outside a bound folder. An enrollment copies ignored files
and Git metadata too. Do not use this preview on a live personal registry.";

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let service = args.first().is_some_and(|s| s == "__serve");
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if service => {
            println!("{}", e.to_string().replace('\n', " "));
            ExitCode::FAILURE
        }
        Err(e) => e.report(),
    }
}

fn usage_lines(cmd: &str) -> impl Iterator<Item = &'static str> + '_ {
    HELP.lines()
        .filter_map(|line| line.strip_prefix("  bay "))
        .filter(move |line| {
            let mut words = line.split_whitespace();
            let mut name = words.next();
            while name.is_some() && name != Some(cmd) && words.next() == Some("|") {
                name = words.next();
            }
            name == Some(cmd)
        })
}

fn unknown_command(cmd: &str) -> Error {
    clap::Error::raw(
        clap::error::ErrorKind::UnknownArgument,
        format!("unknown command {cmd:?}; see bay --help\n"),
    )
    .into()
}

// Match only the public command words, never words in the explanatory
// column. Help supports both "entry status | reset" and "entry status|reset".
fn topic(line: &str, path: &[String]) -> bool {
    let Some((verb, rest)) = path.split_first() else {
        return true;
    };
    let syntax = line.split_once("  ").map_or(line, |(syntax, _)| syntax);
    let mut words = syntax.split_ascii_whitespace();
    words.next();
    while let Some(option) = words.next() {
        if option.split('|').any(|name| name == verb) {
            return rest.iter().all(|part| words.next() == Some(part.as_str()));
        }
        if words.next() != Some("|") {
            break;
        }
    }
    false
}

fn usage(path: &[String]) -> Result<()> {
    let cmd = path[0].as_str();
    if cmd == "enroll" && path.len() == 1 {
        return workspace::enroll(Path::new(""), &["enroll".into(), "--help".into()]).map(|_| ());
    }
    let command_words = path[1..].iter().all(|word| {
        word.starts_with(|c: char| c.is_ascii_lowercase())
            && word
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    });
    let mut lines = usage_lines(cmd)
        .filter(|line| command_words && topic(line, &path[1..]))
        .peekable();
    if lines.peek().is_none() {
        if path.len() > 1 && usage_lines(cmd).next().is_some() {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::UnknownArgument,
                format!("unknown help topic; see bay {cmd} --help\n"),
            )
            .into());
        }
        return Err(unknown_command(cmd));
    }
    for line in lines {
        println!("  bay {line}");
    }
    if cmd == "herdr" {
        println!(
            "\nRemember and Forget change only this registry's dashboard target. Review with -n, then replace -n with --confirm PLAN. Reopen bay -i; each action still needs review."
        );
    } else {
        println!(
            "\nUse --id NAME_OR_UUID outside a bound folder. A dry run (-n) never approves a change."
        );
    }
    Ok(())
}

fn report_owner(owner: &str, initialized: bool) -> Result<()> {
    use std::io::Write;
    let mut out = io::stdout().lock();
    writeln!(out,"{owner}").and_then(|()|out.flush()).map_err(|err|{
        if initialized{
            Error::Refused("Registry initialized but output failed. Run bay owner with the same BAY_HOME to read its identity.".into())
        }else{
            err.into()
        }
    })
}

fn run(mut args: Vec<String>) -> Result<()> {
    let bare = args.is_empty();
    if bare {
        args.push("open".into())
    } else if args.len() > 1
        && !matches!(
            args[0].as_str(),
            "help" | "version" | "--version" | "-h" | "--help"
        )
        && matches!(args[args.len() - 1].as_str(), "--help" | "-h")
        && args[1..args.len() - 1]
            .iter()
            .all(|word| !word.starts_with('-'))
    {
        let end = if args[0] == "enroll" {
            1
        } else {
            args.len() - 1
        };
        return usage(&args[..end]);
    } else if args[0] == "--entry" {
        args.insert(0, "open".into());
    }
    let cmd = args[0].as_str();
    match cmd {
        "help" if args.len() > 1 && !matches!(args[1].as_str(), "-h" | "--help") => {
            return usage(&args[1..]);
        }
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            return Ok(());
        }
        "version" | "--version" => {
            println!("bay {} (Rust preview)", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "verify"
            if args
                .get(1)
                .is_some_and(|s| s == "--set" || s.starts_with("--set=")) =>
        {
            return backup_set::verify(&args);
        }
        "verify" => return Ok(bay_transfer::run(Path::new(""), &args)?),
        "combine" => return portable::combine(&args),
        "tool" if matches!(&args[1..], [op, flag, ..] if op == "verify" && matches!(flag.as_str(), "--bundle" | "--group-bundle")) =>
        {
            let [_, _, _, dir, flag, pin] = &args[..] else {
                return Err(Error::Refused(
                    "usage: bay tool verify --bundle|--group-bundle DIR --sha256 PIN".into(),
                ));
            };
            require!(flag == "--sha256", "expected --sha256 MANIFEST_PIN");
            if args[2] == "--group-bundle" {
                return group::verify_bundle(Path::new(dir), pin);
            }
            return recipe::verify_bundle(Path::new(dir), pin);
        }
        _ => (),
    }
    // Public verbs must have usage. A typo must not even open the registry.
    if !matches!(cmd, "__serve" | "zellij-present") && usage_lines(cmd).next().is_none() {
        return Err(unknown_command(cmd));
    }
    let root = store::root()?;
    let mount = vault::admit(&root)?;
    match cmd {
        "export" if args.iter().any(|a| a == "--all") => {
            store::owner(&root)?;
            return Ok(bay_msb::backup(&root, &args)?);
        }
        "import"
            if args
                .iter()
                .any(|a| a == "--fork-prefix" || a.starts_with("--fork-prefix=")) =>
        {
            store::owner(&root)?;
            return Ok(bay_msb::backup(&root, &args)?);
        }
        "move" | "import"
            if cmd == "move"
                || args.iter().any(|a| {
                    matches!(a.as_str(), "--as" | "--handoff") || a.starts_with("--as=")
                }) =>
        {
            store::owner(&root)?;
            return Ok(bay_msb::backup(&root, &args)?);
        }
        "group" => return group::run(&root, &args[1..]),
        "keygen" | "import" | "transfer" | "rekey" => {
            return Ok(bay_transfer::run(&root, &args)?);
        }
        _ => (),
    }
    if cmd == "init" {
        require!(
            args.len() == 1 || args[1..] == ["--encrypted"],
            "usage: bay init [--encrypted]"
        );
        require!(
            args.len() == 1 || mount.is_some(),
            "set BAY_HOME to an unlocked NAME.bay-vault mount"
        );
        return report_owner(&store::init(&root)?, true);
    }
    let owner = store::owner(&root)?;
    match cmd {
        "emergency-stop" if args[1..].iter().any(|arg| arg == "--all") => {
            let flags = &args[1..];
            require!(
                flags == ["--all"]
                    || flags == ["--all", "--revoke"]
                    || flags == ["--revoke", "--all"],
                "usage: bay emergency-stop --all [--revoke]"
            );
            runtime::emergency_all(&root, &owner, flags.len() == 2)
        }
        "wip" if matches!(&args[1..], [verb, flag, ..] if verb == "unschedule" && flag == "--account") => {
            wip::cancel_account(&root, &owner, &args[2..])
        }
        "policy" if args.get(1).is_some_and(|verb| verb == "withdraw") => {
            runtime::withdraw_grants(&root, &owner, &args[2..])
        }
        "policy" if args.get(1).is_some_and(|verb| verb == "inventory") => match &args[2..] {
            [flag, alias] if flag == "--account" => {
                runtime::grant_inventory(&root, &owner, runtime::InventoryTarget::Account(alias))
            }
            [flag, name] if flag == "--route" => {
                runtime::grant_inventory(&root, &owner, runtime::InventoryTarget::Route(name))
            }
            [flag] if flag == "--boot" => runtime::routes::boot_inventory(&root, &owner),
            rest => runtime::routes::deadlines(&root, &owner, rest),
        },
        "registry" if args[1..] == ["defaults"] => config::defaults_inventory(&root, &owner),
        "registry" if args[1..] == ["storage"] => actions::output(&serde_json::json!({
            "owner": owner,
            "required_mount": mount.as_ref().map(|_| "fuse.gocryptfs"),
            "scope": "registry",
        })),
        "registry" if args.get(1).is_some_and(|verb| verb == "backfill") => {
            store::backfill(&root, &owner, &args[2..])
        }
        "adapter" => adapter::serve(&root, owner, &args[1..]),
        "herdr" => herdr::run(&root, &args),
        "tmux" => tmux::run(&root, &args),
        "zellij" => zellij::run(&root, &args),
        "zellij-present" => zellij::present(&root, &args[1..]),
        "owner" if args.len() == 1 => report_owner(&owner, false),
        "__serve" if args.len() == 2 => {
            let id = Uuid::parse_str(&args[1])
                .map_err(|_| Error::Refused("invalid workspace".into()))?;
            let ws = root.join("workspaces").join(id.to_string());
            store::private(&ws)?;
            runtime::serve(&root, &ws)
        }
        "operator" if args.get(1).is_some_and(|verb| verb == "inventory") => {
            operator::inventory(&root, &owner, &args[2..])
        }
        "trial" => trial::run(&root, &args),
        "tool" => tools::run(&root, &owner, &args[1..]),
        "trash" => trash::run(&root, &args[1..]),
        "default" => opening::run(&root, &owner, &args),
        "fork" => fork::run(&root, &args),
        "kit" if args.get(1).is_some_and(|s| s == "export") => dispatch(&root, args, false),
        "kit" => kit::run(&root, &args),
        "upgrade" => upgrade::run(&root, &args),
        "entry"
            if args
                .iter()
                .take_while(|s| s.as_str() != "--")
                .any(|s| s == "--preset" || s.starts_with("--preset=")) =>
        {
            Ok(bay_msb::run(&root, &args)?)
        }
        "catalog" => Ok(bay_catalog::run(&root, &args)?),
        "profile" if matches!(&args[1..], [verb, flag, ..] if verb == "refresh" && flag == "--followers") => {
            followers::run(&root, &args)
        }
        "absorb" if matches!(&args[1..], [flag, _, group, ..] if flag == "--file" && group == "--followers") => {
            followers::run(&root, &args)
        }
        "profile"
            if !matches!(
                args.get(1).map(String::as_str),
                Some("status" | "refresh" | "repair")
            ) =>
        {
            Ok(bay_profiles::run(&root, &args)?)
        }
        "image" if matches!(args.as_slice(),[_,add,flag,_] if add=="add" && flag=="--qemu") => {
            qemu::add(&root, Path::new(&args[3]))
        }
        "image" if args.get(2).is_some_and(|s| s == "--oci") => {
            let [_, add, _, path, flag, digest] = args.as_slice() else {
                return Err(Error::Refused(
                    "image add --oci LAYOUT --digest sha256:HEX".into(),
                ));
            };
            require!(
                add == "add" && flag == "--digest",
                "image add --oci LAYOUT --digest sha256:HEX"
            );
            image::import(&root, path, digest)
        }
        "image" => Ok(bay_msb::create(&root, &args)?),
        "enroll"
            if args
                .iter()
                .take_while(|s| s.as_str() != "--")
                .any(|s| s == "--image" || s.starts_with("--image=")) =>
        {
            Ok(bay_msb::create(&root, &args)?)
        }
        "enroll" => workspace::enroll(&root, &args).map(|_| ()),
        "list" => dashboard::list(&root, &args[1..]),
        "desktop" => dashboard::desktop::run(&root, &args[1..]),
        "-i" | "--interactive" => dashboard::browse(&root, &args[1..]),
        "open" | "start" | "stop" | "emergency-stop" | "shell" | "exec" | "watch" | "attach"
        | "terminals" | "keep-running" | "capacity" | "resources" | "status" | "plan"
        | "checkpoint" | "wip" | "ancestry" | "restore" | "peer" | "sealed" | "policy"
        | "migrate" | "mode" | "manifest" | "task" | "recipe" | "clone" | "remap" | "exchange"
        | "entry" | "rename" | "config" | "profile" | "apply" | "absorb" | "undo" | "resolve"
        | "operator" | "export" | "observe" => dispatch(&root, args, bare),
        _ => Err(clap::Error::raw(
            clap::error::ErrorKind::UnknownArgument,
            format!("invalid command or arguments for {cmd:?}; see bay --help\n"),
        )
        .into()),
    }
}

fn take_id(args: &mut Vec<String>) -> Result<Option<String>> {
    let n = args.iter().position(|s| s == "--").unwrap_or(args.len());
    if args[0] == "export" && args.get(1).is_some_and(|a| !a.starts_with('-')) {
        return Ok(Some(args.remove(1)));
    }
    if let Some(index) = args[..n].iter().position(|s| s == "--id") {
        require!(
            index + 1 < n && !args[index + 1].starts_with('-'),
            "expected an ID after --id"
        );
        args.remove(index);
        return Ok(Some(args.remove(index)));
    }
    if matches!(
        args[0].as_str(),
        "start"
            | "stop"
            | "shell"
            | "status"
            | "plan"
            | "open"
            | "watch"
            | "terminals"
            | "exec"
            | "emergency-stop"
            | "capacity"
            | "resources"
    ) {
        let end = if args[0] == "stop" {
            args[..n]
                .iter()
                .position(|s| matches!(s.as_str(), "--confirm" | "--receipt"))
                .unwrap_or(n)
        } else {
            n
        };
        if let Some(i) = args[1..end].iter().position(|s| !s.starts_with('-')) {
            return Ok(Some(args.remove(i + 1)));
        }
    }
    Ok(None)
}

fn open_override(args: &mut Vec<String>) -> Result<Option<String>> {
    if args[0] != "open" {
        return Ok(None);
    }
    let Some(index) = args.iter().position(|s| s == "--entry") else {
        return Ok(None);
    };
    require!(
        args.get(index + 1)
            .is_some_and(|name| !name.starts_with('-') && !name.is_empty()),
        "expected an entry name"
    );
    require!(args[index - 1] != "--id", "expected an ID after --id");
    let command = args.drain(index..index + 2).nth(1).unwrap();
    require!(
        match &args[1..] {
            [] => true,
            [id] => !id.starts_with('-') && !id.is_empty(),
            [flag, id] => flag == "--id" && !id.starts_with('-') && !id.is_empty(),
            _ => false,
        },
        "use bay open [--id ID] --entry NAME"
    );
    Ok(Some(command))
}

fn dispatch(root: &Path, mut args: Vec<String>, bare: bool) -> Result<()> {
    if args[0] == "open" && args.iter().any(|arg| arg == "--expect") {
        return opening::pinned(root, &args[1..]);
    }
    if args[0] == "status" && args.iter().any(|arg| arg == "--expect") {
        return opening::indicator(root, &args[1..]);
    }
    let choice = open_override(&mut args)?;
    let id = take_id(&mut args)?;
    require!(
        args[0] != "terminals" || args.len() == 1,
        "use bay terminals [NAME_OR_UUID] or bay terminals --id NAME_OR_UUID"
    );
    let selected = workspace::select(root, id.as_deref(), args[0] == "open")?;
    let Some((ws, cfg)) = selected else {
        let selected = match bay_core::resolve(root, id.as_deref()) {
            Ok(p) => p,
            Err(bay_core::Error::Unbound) if bare => return workspace::wizard(root),
            Err(e) => return Err(e.into()),
        };
        require!(
            !(args[0] == "stop" && args.len() > 1),
            "independent VM stop does not support checkpoint flags"
        );
        if let Some(command) = choice {
            args[0] = match command.as_str() {
                "shell" => "shell",
                "default" => "open",
                "none" => "start",
                _ => {
                    return Err(Error::Refused(
                        "named entries require a host-managed workspace".into(),
                    ));
                }
            }
            .into();
        }
        return vm(root, args, &selected.id);
    };
    let session = sealed::session::Operation::parse(&args);
    if id.is_none() {
        // Implicit selection checks for overlapping VM bindings under a
        // shared registry lock before the selected command takes its locks.
        match (bay_core::resolve(root, None), session) {
            (Err(bay_core::Error::Unbound), _) => (),
            (Err(bay_core::Error::Io(e)), Some(op)) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(op.registry_busy());
            }
            (Err(e), _) => return Err(e.into()),
            (Ok(_), _) => {
                return Err(Error::Refused(
                    "binding overlaps a legacy VM; use --id".into(),
                ));
            }
        }
    }
    let origin = if id.is_some() {
        opening::Origin::Explicit
    } else if args[0] == "open" {
        opening::Origin::Folder
    } else {
        opening::Origin::Binding
    };
    if let Some(command) = choice {
        match command.as_str() {
            "default" => (),
            "none" => args[0] = "start".into(),
            "shell" if cfg.barrier.kind == "fullvm" => (),
            "shell" if cfg.barrier.private_kernel() => args[0] = "shell".into(),
            "shell" => return terminal_action(&ws, &cfg, "shell-only", origin),
            name => {
                require!(
                    !cfg.barrier.private_kernel(),
                    "named entries are inactive on VM barriers"
                );
                if cfg.named(name)?.kind == "none" {
                    return runtime::selected_client(&ws, &cfg, "start", origin);
                }
                return terminal_action(&ws, &cfg, &format!("named {name}"), origin);
            }
        }
    }
    // Only a leading option can request a notification. In particular a
    // label, agent argument or profile value is never a desktop permission.
    if matches!(args[0].as_str(), "checkpoint" | "stop")
        && args.get(1).is_some_and(|a| a == "--notify")
    {
        args.remove(1);
        let stop = args[0] == "stop";
        if stop {
            require!(
                args.len() == 1 || args[1..] == ["--checkpoint"],
                "stop --notify [--checkpoint]"
            );
        } else {
            let flags = match &args[1..] {
                [flag, rest @ ..] if flag == "--save-anyway" => rest,
                flags => flags,
            };
            require!(
                flags.is_empty() || matches!(flags,[flag,_] if flag=="--label"),
                "checkpoint --notify [--save-anyway] [--label TEXT]"
            );
        }
        let result = selected_action(root, ws, cfg, args, session, origin);
        use bay_profiles::DesktopAlert;
        let alert = match (stop, result.is_ok()) {
            (false, true) => DesktopAlert::SaveCompleted,
            (false, false) => DesktopAlert::SaveReview,
            (true, true) => DesktopAlert::StopCompleted,
            (true, false) => DesktopAlert::StopReview,
        };
        if !alert.send() {
            use std::io::Write;
            let _ = writeln!(
                io::stderr().lock(),
                "Desktop alert unavailable. Command result unchanged."
            );
        }
        return result;
    }
    selected_action(root, ws, cfg, args, session, origin)
}

fn entry_receipts(root: &Path, ws: &Path, cfg: &config::Config) -> Result<()> {
    let reports = actions::preset_receipts(root, ws, cfg)?;
    let complete = reports.values().all(|row| row.receipt.is_some());
    actions::output(&serde_json::json!({
        "workspace":cfg.id,"generation":cfg.generation,"commands":reports,"complete":complete
    }))?;
    require!(
        complete,
        "Some command receipts could not be verified. Inspect before opening."
    );
    Ok(())
}

fn selected_action(
    root: &Path,
    ws: std::path::PathBuf,
    cfg: config::Config,
    mut args: Vec<String>,
    session: Option<sealed::session::Operation>,
    origin: opening::Origin,
) -> Result<()> {
    let cmd = args[0].as_str();
    let rest = &args[1..];
    if let ("entry", [op, flag]) = (cmd, rest) {
        use actions::PresetCheck;
        if op == "list" {
            let check = match flag.as_str() {
                "--directories" => PresetCheck::Directories,
                "--tools" => PresetCheck::Tools,
                "--check" => PresetCheck::Combined,
                "--receipts" => return entry_receipts(root, &ws, &cfg),
                _ => {
                    return Err(Error::Refused(
                        "Use bay entry list [--receipts|--directories|--tools|--check]".into(),
                    ));
                }
            };
            return actions::preset_checks(root, &ws, &cfg, check);
        }
    }
    if cmd == "entry" && rest == ["list"] {
        let entries = cfg.entries.iter().map(|(name, entry)| serde_json::json!({
            "name":name,"kind":entry.kind,"when":entry.when_or_default(),"on_exit":entry.on_exit.unwrap_or_default()
        })).collect::<Vec<_>>();
        return actions::output(&serde_json::json!({
            "default":cfg.entry.kind, "entries":entries, "available":!cfg.barrier.private_kernel()
        }));
    }
    // Route withdrawal is independent of a successful shutdown, even if
    // guest custody is unresolved and the Process cannot be declared idle.
    if cmd == "emergency-stop" && rest == ["--revoke"] {
        return runtime::stop_and_revoke(&ws, &cfg);
    }
    let vm = cfg.barrier.private_kernel();
    if cmd == "stop" && !rest.is_empty() && rest != ["--checkpoint"] {
        return runtime::stop::command(root, &ws, &cfg, &args);
    }
    if vm && cmd == "policy" && rest == ["revoke", "--all"] {
        return Ok(bay_broker::revoke_all(&ws)?);
    }
    if (vm
        && matches!(
            cmd,
            "start" | "open" | "shell" | "exec" | "stop" | "emergency-stop"
        ))
        || (matches!(cmd, "stop" | "emergency-stop") && machine::present(&ws)?)
    {
        return machine::handle(root, &ws, &cfg, &args, None);
    }
    require!(
        !vm || !matches!(
            cmd,
            "watch" | "terminals" | "keep-running" | "attach" | "policy"
        ) || (cmd == "policy" && rest.first().is_some_and(|verb| verb == "audit")),
        "VM Draft supports open, shell, start, exec and stop; no process terminal or network grants"
    );
    if let Some(op) = session {
        return op.run(root, &ws, &args);
    }
    let peer_gate = operator::PeerDecision {
        root,
        ws: &ws,
        cfg: &cfg,
    };
    match cmd {
        "resolve" if rest.is_empty() => dashboard::guided_resolve(root, &ws, &cfg, None),
        "resolve" if matches!(rest, [arg] if arg.starts_with("--path=")) => {
            dashboard::guided_resolve(root, &ws, &cfg, rest[0].strip_prefix("--path="))
        }
        "resolve" if matches!(rest, [flag, file] if flag == "--path" && !file.starts_with('-')) => {
            dashboard::guided_resolve(root, &ws, &cfg, Some(&rest[1]))
        }
        "peer"
            if matches!(
                rest.first().map(String::as_str),
                Some(
                    "identity"
                        | "request"
                        | "requests"
                        | "answer"
                        | "accept"
                        | "receipt"
                        | "prepare-poll"
                        | "cancel-request"
                        | "poll"
                        | "poll-receipt"
                        | "serve-status"
                )
            ) =>
        {
            Ok(bay_peers::device(root, &ws, rest, git::remote_status)?)
        }
        "peer" if rest == ["pending"] => {
            actions::output(
                &cfg.peers
                    .pending(root, cfg.id, cfg.generation, &cfg.owner)?,
            )
        }
        "peer" if rest == ["channels"] => actions::output(&actions::channel_review(root, &cfg)?),
        "peer"
            if rest
                .first()
                .is_some_and(|v| matches!(v.as_str(), "accept-file" | "accept-change")) =>
        {
            let omission = std::cell::Cell::new(None);
            let save = |receiver: &std::path::Path, operation: &str| {
                let approved = config::load(root, receiver).map_err(io::Error::other)?;
                let report = sealed::automatic::save_prepared(
                    receiver,
                    &approved,
                    "peer-accept",
                    None,
                    Some(operation),
                );
                omission.set(report.omission);
                report.result.map(|_| ()).map_err(io::Error::other)
            };
            let policy = bay_peers::Acceptance {
                generation: cfg.generation,
                save_before_restore: cfg.checkpoints.before("restore"),
                before_save: cfg.checkpoints.before("peer-accept").then_some(&save),
                retain: cfg.checkpoints.limit(),
            };
            let result = bay_peers::accept(root, &ws, rest, policy, peer_gate);
            sealed::automatic::warn_omission(omission.get());
            actions::peer_file_result(&cfg, result?)
        }
        "peer"
            if matches!(
                rest.first().map(String::as_str),
                Some("git-review" | "recovery-review" | "profile-review")
            ) =>
        {
            use bay_catalog::Review;
            let (target, flags) = bay_peers::OfferTarget::parse(&rest[1..])?;
            let kind = match rest[0].as_str() {
                "git-review" => Review::Git,
                "recovery-review" => Review::Recovery,
                "profile-review" => Review::Profiles,
                _ => unreachable!(),
            };
            require!(
                flags.is_empty() || flags == ["--defra"],
                "expected only optional --defra"
            );
            let (lock, deadline, needs_review) = bay_catalog::review_signal(
                root,
                &cfg.id.to_string(),
                cfg.generation,
                kind,
                !flags.is_empty(),
            )?;
            let signal = match kind {
                Review::Git => bay_peers::Signal::Git(needs_review),
                Review::Recovery => bay_peers::Signal::Recovery(needs_review),
                Review::Profiles => bay_peers::Signal::Profiles(needs_review),
            };
            Ok(bay_peers::review(
                root, &ws, target, &lock, deadline, signal,
            )?)
        }
        "peer" if rest.first().is_some_and(|v| v == "verdict") => {
            trial::verdict(root, &ws, &cfg, &rest[1..])
        }
        "peer" if rest.first().is_some_and(|v| v == "transform") => {
            task::project(root, &ws, &rest[1..])
        }
        "exchange" if rest.first().is_some_and(|s| s == "receipts") => {
            let selected = match &rest[1..] {
                [] => None,
                [id] => Some(id.as_str()),
                _ => return Err(Error::Refused("exchange receipts [PLAN_ID]".into())),
            };
            let records = actions::exchange_receipts(root, &ws, &cfg, selected)?;
            if selected.is_some() {
                actions::output(&records[0])
            } else {
                actions::output(&records)
            }
        }
        "wip" => wip::run(root, &ws, &cfg, rest),
        "clone" => runtime::clone::run(root, &ws, &cfg, rest),
        "sealed" => sealed::run(root, &ws, &args),
        "checkpoint" if rest.first().is_some_and(|s| s == "key") => {
            sealed::keys::run(root, &ws, rest)
        }
        "peer" => bay_peers::run(root, &ws, &args, peer_gate),
        "attach" => {
            require!(
                io::stdin().is_terminal() && io::stdout().is_terminal(),
                "attach needs a terminal"
            );
            let (token, primary) = match rest {
                [] => return clients::pick_shell(&ws, &cfg),
                [id] => (id, false),
                [flag, id] if flag == "--primary" => (id, true),
                _ => {
                    return Err(Error::Refused(
                        "use bay attach [SHELL_UUID | --primary LAUNCH_UUID] [--id ID]".into(),
                    ));
                }
            };
            let id = Uuid::parse_str(token)
                .map_err(|_| Error::Refused("expected terminal UUID from bay terminals".into()))?;
            if primary {
                return clients::primary(&ws, &cfg, id);
            }
            runtime::client(&ws, &cfg, &format!("attach {id}"))
        }
        "terminals" if rest.is_empty() => runtime::client(&ws, &cfg, "terminals"),
        "keep-running" => {
            let [flag, token] = rest else {
                return Err(Error::Refused(
                    "use bay keep-running --confirm COUNTDOWN_UUID".into(),
                ));
            };
            require!(
                flag == "--confirm"
                    && Uuid::parse_str(token).is_ok_and(|id| id.to_string() == *token),
                "use the shutdown.countdown UUID from bay terminals"
            );
            runtime::client(&ws, &cfg, &format!("keep-running {token}"))
        }
        "resources" => resource_view::report(&ws, &cfg, rest),
        "policy" if rest.first().is_some_and(|cmd| cmd == "required") => {
            runtime::routes::required(root, &ws, cfg.generation, &rest[1..])
        }
        "policy" if rest == ["runtime"] => {
            actions::output(&runtime::routes::Reading::read(&ws, &cfg)?)
        }
        "policy" if rest.first().is_some_and(|s| s == "runtime") => {
            runtime::routes::check_run(&ws, &cfg, &rest[1..])
        }
        "policy" => {
            let command = bay_broker::PolicyCommand::parse(&args)?;
            let _guard = command
                .grant_approval()
                .map(|grant| operator::grant(root, &ws, &cfg, grant))
                .transpose()?;
            Ok(command.run(&ws)?)
        }
        "status" if rest.first().is_some_and(|flag| flag == "--tab-label") => {
            clients::print_label(&cfg, rest)
        }
        "status" if rest.iter().any(|s| s == "--compact") => {
            let git = rest.iter().any(|v| v == "--git");
            let json = rest.iter().any(|v| v == "--json");
            require!(
                rest.len() == 1 + usize::from(git) + usize::from(json),
                "usage: bay status [ID] --compact [--git] [--json]"
            );
            dashboard::indicator(root, &ws, &cfg, git, json)
        }
        "status" | "plan" => {
            require!(
                rest.iter()
                    .all(|v| matches!(v.as_str(), "--json" | "--git" | "--conversation")),
                "usage: bay {cmd} [ID] [--json] [--git] [--conversation]"
            );
            dashboard::describe(
                root,
                &ws,
                &cfg,
                cmd == "plan" || rest.iter().any(|v| v == "--json"),
                rest.iter().any(|v| v == "--git"),
                rest.iter().any(|v| v == "--conversation"),
            )
        }
        "stop" if rest == ["--checkpoint"] => runtime::client(&ws, &cfg, "checkpoint-stop"),
        "open" | "watch" | "shell" | "start" | "stop" | "emergency-stop" => {
            require!(rest.is_empty(), "unexpected arguments");
            if cmd == "open" {
                return open_terminal(root, &ws, &cfg, origin);
            }
            terminal_action(&ws, &cfg, cmd, origin)
        }
        "exec" => {
            require!(
                rest.first().is_some_and(|s| s == "--"),
                "usage: bay exec [ID] -- COMMAND ..."
            );
            runtime::execute(&ws, &cfg, &rest[1..], origin)
        }
        "checkpoint"
            if !vm
                && matches!(rest,[cmd,..] if matches!(cmd.as_str(), "list" | "lookup" | "usage" | "receipts"))
                && matches!(runtime::state(&ws).as_str(), "running" | "detached") =>
        {
            actions::running_history(&ws, &cfg, rest)
        }
        "checkpoint"
            if !vm
                && matches!(rest,[cmd,_,..] if cmd=="pin" || cmd=="unpin")
                && matches!(runtime::state(&ws).as_str(), "running" | "detached") =>
        {
            require!(
                rest[0] == "pin",
                "Stop before unpinning; other checkpoints may expire"
            );
            runtime::pin::command(&ws, &cfg, &rest[1], &rest[2..])
        }
        "checkpoint"
            if !vm
                && matches!(rest,[cmd,_,..] if cmd=="budget")
                && matches!(runtime::state(&ws).as_str(), "running" | "detached") =>
        {
            runtime::budget::command(&ws, &cfg, &rest[1], &rest[2..])
        }
        "checkpoint"
            if matches!(rest,[first,..] if matches!(first.as_str(),"-n"|"--dry-run"|"--confirm"))
                || matches!(rest,[label,_,_,..] if label=="--label") =>
        {
            actions::manual_command(root, &ws, &cfg, &args)
        }
        "checkpoint"
            if rest.is_empty()
                || matches!(
                    rest.first().map(String::as_str),
                    Some("--label" | "--save-anyway")
                ) =>
        {
            let approved = rest.first().is_some_and(|s| s == "--save-anyway");
            if approved {
                args.remove(1);
            }
            let rest = &args[1..];
            require!(
                rest.is_empty()
                    || matches!(rest,[label,value] if label=="--label"
                    && !matches!(value.as_str(), "-n" | "--dry-run" | "--confirm")),
                "checkpoint [--save-anyway] [--label TEXT]"
            );
            actions::manual_save(root, &ws, &cfg, &args, approved, None)
        }
        _ => actions::stopped_at(root, &ws, &args, cfg.generation),
    }
}

#[test]
fn comparisons_reject_reconfiguration_between_selection_and_inspection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?.join("state");
    store::init(&root)?;
    let id = Uuid::new_v4();
    let ws = root.join("workspaces").join(id.to_string());
    store::dir(&ws)?;
    store::dir(&ws.join("project"))?;
    let input = format!("id='{id}'\nname='demo'\n[workspace]\nmode='copy'\nseed='empty'\n");
    let revised = config::resolve(&root, &input, 2)?;
    store::put(&ws.join("bay.lock"), toml::to_string(&revised)?.as_bytes())?;
    bay_history::save(&ws, "origin", None, None)?;
    for [command, op, value] in [
        ["checkpoint", "changes", "origin"],
        ["checkpoint", "diff", "origin"],
        ["restore", "origin", "-n"],
        ["export", "--out=backup", "-n"],
        ["export", "--out=backup", "--key=key"],
        ["export", "--compare=backup", "--key=key"],
        ["policy", "required", "--check"],
        ["profile", "status", "--compare"],
        ["profile", "status", "--files"],
        ["profile", "status", "--updates"],
        ["profile", "status", "--recovery"],
        ["config", "refresh", "-n"],
        ["config", "explain", "--sources"],
        ["config", "recover", "-n"],
        ["absorb", "--profile", "daily"],
        ["absorb", "--file", "daily"],
        ["apply", "--path", "note"],
        ["undo", "latest", "-n"],
        ["checkpoint", "browse", "origin"],
        ["checkpoint", "pin", "origin"],
        ["rename", "replacement", "-n"],
    ] {
        let selection = config::resolve(&root, &input, 1)?;
        let mut args = vec![command.into(), op.into(), value.into()];
        if command == "profile" && value == "--compare" {
            args.push(format!("daily@{}", "a".repeat(64)));
        }
        let err = selected_action(
            &root,
            ws.clone(),
            selection,
            args,
            None,
            opening::Origin::Explicit,
        )
        .unwrap_err();
        assert!(err.to_string().contains("Workspace changed"), "{err}");
    }
    Ok(())
}

fn require_terminal() -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "use a terminal or bay exec"
    );
    Ok(())
}

fn terminal_action(
    ws: &Path,
    cfg: &config::Config,
    cmd: &str,
    origin: opening::Origin,
) -> Result<()> {
    if matches!(cmd, "watch" | "shell" | "shell-only") || cmd.starts_with("named ") {
        require_terminal()?;
    }
    runtime::selected_client(ws, cfg, cmd, origin)
}

fn open_terminal(
    root: &Path,
    ws: &Path,
    cfg: &config::Config,
    origin: opening::Origin,
) -> Result<()> {
    require_terminal()?;
    // Keep the same connection: never turn a rejoin into a fresh launch.
    if let Ok(stream) = runtime::connect(ws) {
        return runtime::rejoin(ws, cfg, stream);
    }
    cold_open(root, ws, cfg, origin)
}

// A stopped selection must not turn into a rejoin while the operator
// is considering preferences or authorizing the cold launch.
fn cold_open(root: &Path, ws: &Path, cfg: &config::Config, origin: opening::Origin) -> Result<()> {
    match workspace::offer(root, ws, cfg, origin) {
        Ok(Some(approved)) => {
            drop(origin.recheck(root, ws, &approved)?);
            return runtime::selected_client(ws, &approved, "fresh open", origin);
        }
        Err(error @ Error::MigrationRequired(_)) if io::stderr().is_terminal() => {
            eprintln!("{error}");
            let answer = bay_terminal::approval(
                io::stderr(),
                &format!(
                    "{} · Approved barrier: {}. Type open to use it unchanged or Enter to cancel: ",
                    cfg.name, cfg.barrier.kind
                ),
            )?;
            require!(answer == "open", "open cancelled");
            drop(origin.recheck(root, ws, cfg)?);
        }
        Err(error) => return Err(error),
        Ok(None) => {}
    }
    runtime::selected_client(ws, cfg, "fresh open", origin)
}

fn vm(root: &Path, mut args: Vec<String>, id: &str) -> Result<()> {
    let cmd = args[0].as_str();
    match cmd {
        "status" | "plan" => {
            require!(
                args.len() == 1 || args[1..] == ["--json"],
                "unexpected arguments"
            );
            return Ok(bay_core::inspect(
                root,
                cmd,
                Some(id),
                cmd == "plan" || args.len() == 2,
            )?);
        }
        "open" => {
            args.splice(1..1, ["--id".to_owned(), id.to_owned()]);
        }
        "export" => {
            args.insert(1, id.into());
            return Ok(bay_msb::backup(root, &args)?);
        }
        "start" | "stop" | "shell" | "capacity" | "exec" => {
            let index = args.iter().position(|s| s == "--").unwrap_or(args.len());
            args.insert(index, id.into());
        }
        _ => {
            return Err(Error::Refused(
                "unsupported VM operation in Rust preview".into(),
            ));
        }
    }
    Ok(bay_msb::run(root, &args)?)
}
