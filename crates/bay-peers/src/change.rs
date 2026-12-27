//! An approved path comes from reciprocal policy, not from payload text.
use crate::{Error, Result, digest};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Change<'a> {
    Create {
        result_sha256: String,
        #[serde(borrow)]
        hex: Cow<'a, str>,
    },
    Replace {
        expected_sha256: String,
        result_sha256: String,
        #[serde(borrow)]
        hex: Cow<'a, str>,
    },
    Delete {
        expected_sha256: String,
    },
}

impl<'a> Change<'a> {
    pub(crate) fn new(expected: Option<String>, next: Option<&[u8]>, hex: &'a str) -> Result<Self> {
        Ok(match (expected, next) {
            (None, None) => return Err(Error::ChangeSelection),
            (Some(expected_sha256), None) => Self::Delete { expected_sha256 },
            (None, Some(data)) => Self::Create {
                result_sha256: digest(data),
                hex: hex.into(),
            },
            (Some(expected_sha256), Some(data)) => {
                let result_sha256 = digest(data);
                if expected_sha256 == result_sha256 {
                    return Err(Error::ChangeSelection);
                }
                Self::Replace {
                    expected_sha256,
                    result_sha256,
                    hex: hex.into(),
                }
            }
        })
    }

    pub(crate) fn expected(&self) -> Option<&str> {
        match self {
            Self::Create { .. } => None,
            Self::Replace {
                expected_sha256, ..
            }
            | Self::Delete { expected_sha256 } => Some(expected_sha256),
        }
    }

    pub(crate) fn review(
        &self,
        project: &std::path::Path,
        path: &str,
        bytes: &[u8],
        preview: bool,
        view: &mut serde_json::Value,
    ) -> Result<serde_json::Value> {
        use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
        use serde_json::json;
        use std::{fs::File, io::Read, os::unix::fs::MetadataExt};
        let mut previous = Zeroizing::new(Vec::new());
        let old = if let Some(expected) = self.expected() {
            let file = File::from(
                openat2(
                    File::open(project)?,
                    path,
                    OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                    ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
                )
                .map_err(|_| Error::ChangeBase)?,
            );
            let meta = file.metadata()?;
            if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o111 != 0 {
                return Err(Error::ChangeBase);
            }
            file.take(crate::exchange::MAX_SELECTION as u64 + 1)
                .read_to_end(&mut previous)?;
            if previous.len() > crate::exchange::MAX_SELECTION || digest(&previous) != expected {
                return Err(Error::ChangeBase);
            }
            if preview {
                view["old_hex"] = hex::encode(&previous).into();
            }
            Some(json!({"sha256":expected, "bytes":previous.len(), "mode":meta.mode() & 0o777}))
        } else {
            None
        };
        let (operation, effect) = match self {
            Self::Create { .. } => ("create", "CREATE private Draft file (0600)."),
            Self::Replace { .. } => ("replace", "REPLACE matching Draft file and set mode 0600."),
            Self::Delete { .. } => ("delete", "DELETE matching Draft file."),
        };
        let new = (!matches!(self, Self::Delete { .. })).then(|| {
            if preview {
                view["new_hex"] = hex::encode(bytes).into();
            }
            json!({"sha256":digest(bytes), "bytes":bytes.len(), "mode":0o600})
        });
        if preview {
            view["diff"] = bay_reconcile::content_diff(
                old.as_ref().map(|_| previous.as_slice()),
                new.as_ref().map(|_| bytes),
            )
            .into();
        }
        Ok(
            json!({"path":path,"operation":operation,"old":old,"new":new,
            "effect":format!("{effect} Undo requires the resulting tree to remain unchanged. No Apply, execution or reply.")}),
        )
    }

    pub(crate) fn decode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let (hex, result) = match self {
            Self::Create { hex, result_sha256 }
            | Self::Replace {
                hex, result_sha256, ..
            } => (hex, result_sha256),
            Self::Delete { .. } => return Ok(Zeroizing::new(Vec::new())),
        };
        let bytes = Zeroizing::new(hex::decode(hex.as_ref()).map_err(|_| Error::Custody)?);
        if digest(&bytes) != *result || self.expected() == Some(result) {
            return Err(Error::Custody);
        }
        Ok(bytes)
    }
}
