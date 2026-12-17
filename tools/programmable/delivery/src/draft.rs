use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::{Artifact, Compiler, Error, Job, Result, Runtime, Target};

pub(crate) const BAY: &str = "0f4b28b123156ada81e067b3a6c50759789a9ee81af70b51af02450e2bf46d75";
pub(crate) const BURN: &str = "83f55281a7dba585916a064fc01d20b3b5c195d4814e0bbc4d9c6836f4c79422";
pub(crate) const JAVY: &str = "b139108d434a0ccb658a7b83e5e82f6945c6e4c26f25fd74cb4a3ac681bb3fa6";
pub(crate) const GENTS: &str = "edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72";

fn stage(src: &Path, dir: &Path, name: &'static str, pin: &str) -> Result<()> {
    if !src.is_file() {
        return Err(Error::NotFile(name));
    }
    let path = dir.join(name);
    fs::copy(src, &path)?;
    let mut hasher = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hasher)?;
    if format!("{:x}", hasher.finalize()) != pin {
        return Err(Error::Pin(name));
    }
    Ok(())
}

pub(crate) struct Host(TempDir);

impl Host {
    pub fn new(runtime: Runtime) -> Result<Self> {
        let host = Self(tempfile::tempdir_in("/tmp")?);
        stage(&runtime.bay, host.0.path(), "bay", BAY)?;
        if let Some(gents) = runtime.gents {
            stage(&gents, host.0.path(), "gents", GENTS)?;
        }
        host.bay(["init"])?;
        Ok(host)
    }

    fn bay(&self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Vec<u8>> {
        let base = self.0.path();
        let result = Command::new(base.join("bay"))
            .current_dir(base)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", base)
            .env("BAY_HOME", base.join("state"))
            .args(args)
            .output()?;
        if !result.status.success() {
            return Err(Error::Bay(
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ));
        }
        Ok(result.stdout)
    }

    pub fn build(&self, compiler: Compiler, job: Job) -> Result<Artifact> {
        let root = self.0.path().join("inputs");
        job.stage(&root.join("double"))?;
        let mut args = vec![
            "enroll",
            "builder",
            "--from",
            "inputs",
            "--quiesced",
            "--network",
            "off",
            "--yes",
        ];
        if let Some((burn, javy)) = compiler.burn.zip(compiler.javy) {
            stage(&burn, &root, "burn", BURN)?;
            stage(&javy, &root, "javy", JAVY)?;
        }
        let gents = self.0.path().join("gents");
        if job.target == Target::Gents {
            args.extend(["--gents-binary", gents.to_str().expect("ASCII temp path")]);
        }
        self.bay(args)?;
        // Only the closed recipe is interpolated; no user paths enter guest argv.
        let script = format!(
            "export PATH=\"$PWD:$PATH\"; {} </dev/null >&2; cat result.afb",
            job.recipe()
        );
        let bytes = self.bay([
            "exec", "builder", "--", "timeout", "-k", "1", "30", "sh", "-ec", &script,
        ])?;
        Artifact::inspect(bytes, job)
    }
}
