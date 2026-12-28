//! Optional overrides only. Enrollment still resolves and rechecks the complete policy.
use super::{Enroll, picker::Picker, prompt};
use crate::{Result, store};
use std::{fs, path::Path};

fn choose(ui: Option<&Picker>, title: &str, choices: &[(&str, &str)]) -> Result<Option<usize>> {
    if let Some(ui) = ui {
        return ui.choose(title, choices);
    }
    eprintln!("{title}");
    for (index, (label, detail)) in choices.iter().enumerate() {
        eprintln!("  {}. {label}: {detail}", index + 1);
    }
    let answer = prompt("Number (blank cancels): ")?;
    if answer.is_empty() {
        return Ok(None);
    }
    let index = answer.parse::<usize>().unwrap_or(0);
    require!(
        (1..=choices.len()).contains(&index),
        "invalid choice; setup cancelled"
    );
    Ok(Some(index - 1))
}

fn image(root: &Path, ui: Option<&Picker>) -> Result<Option<String>> {
    let base = root.join("oci");
    let mut images = Vec::new();
    if super::present(&base)? {
        store::private(&base)?;
        for entry in fs::read_dir(base)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if bay_core::valid_digest(&name) && entry.file_type()?.is_dir() {
                images.push(format!("sha256:{name}"));
            }
        }
    }
    require!(
        !images.is_empty(),
        "No local OCI images. Import one with bay image add before setup."
    );
    images.sort_unstable();
    // Short labels are navigation aids only. Always show and bind the full digest.
    let choices = images
        .iter()
        .map(|id| (&id[..23], id.as_str()))
        .collect::<Vec<_>>();
    let index = choose(ui, "Local OCI image", &choices)?;
    Ok(index.map(|i| images.swap_remove(i)))
}

pub(super) fn configure(root: &Path, opt: &mut Enroll, ui: Option<&Picker>) -> Result<bool> {
    if opt.live {
        opt.barrier = Some("process".into());
    } else {
        let barriers = [
            (
                "Inherit",
                "Use host defaults. Check the resolved barrier in Review.",
            ),
            (
                "Process",
                "Host tools in a process sandbox. No image needed.",
            ),
            (
                "Container",
                "Offline. Use a local OCI image and the host kernel.",
            ),
            (
                "gVisor",
                "Offline OCI image. Requires the runsc userspace kernel.",
            ),
        ];
        let Some(selected) = choose(ui, "Barrier", &barriers)? else {
            return Ok(false);
        };
        opt.barrier =
            [None, Some("process"), Some("container"), Some("gvisor")][selected].map(str::to_owned);
        if matches!(opt.barrier.as_deref(), Some("container" | "gvisor")) {
            opt.oci = image(root, ui)?;
            if opt.oci.is_none() {
                return Ok(false);
            }
        }
    }
    if !opt.live && opt.oci.is_none() {
        let modes = [
            (
                "Inherit",
                "Use the configured policy. Review any required routes.",
            ),
            (
                "Off",
                "No external routes. Clear inherited route requirements.",
            ),
            ("Restricted", "Approved routes only. No brokered Git push."),
            (
                "Balanced",
                "Reviewed service grants. No direct Internet access.",
            ),
        ];
        let Some(selected) = choose(ui, "Network", &modes)? else {
            return Ok(false);
        };
        if selected != 0 {
            opt.network = Some(modes[selected].0.to_ascii_lowercase());
        }
    }
    let entries = [
        (
            "Inherit",
            "Keep the configured command, arguments and working directory.",
        ),
        (
            "Shell",
            "Start the approved shell in the project. Run agents manually.",
        ),
        ("None", "Start without attaching. Open a shell separately."),
    ];
    let Some(selected) = choose(ui, "Entry", &entries)? else {
        return Ok(false);
    };
    if selected != 0 {
        opt.entry = Some(entries[selected].0.to_ascii_lowercase());
    }
    Ok(true)
}
