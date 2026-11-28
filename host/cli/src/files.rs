//! The files zd1 reads and writes: this checkout's default images, the unit's MCU backups, and what an image file is
//! (`zd1 image`, the release manifest's lines).

use std::path::{Path, PathBuf};
use zd1_host::backup::Backup;
use zd1_host::image::{self, Kind};
use zd1_host::upgrade::{Image, Release};
use zd1_host::{Error, Events, Result};

/// The repository (default images, units/): ZD1_REPO, else the directory above with flake.nix and host/.
pub fn repo() -> PathBuf {
    if let Some(r) = std::env::var_os("ZD1_REPO") {
        return r.into();
    }
    let here = std::env::current_dir().unwrap_or_default();
    here.ancestors()
        .find(|d| d.join("flake.nix").exists() && d.join("host").is_dir())
        .map_or(here.clone(), Path::to_path_buf)
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| Error::Failed(format!("{}: {e}", path.display())))
}

pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    std::fs::write(path, data).map_err(|e| Error::Failed(format!("{}: {e}", path.display())))
}

/// A file only this user reads (a key), written new.
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut f| f.write_all(data))
        .map_err(|e| Error::Failed(format!("{}: {e}", path.display())))
}

/// A file as the release manifest describes it: `{file, kind, size, sha256, version, built|stamp}`; `kind` mcu
/// (Intel HEX or the app region's .bin), backup (an MCU backup), system (a gzip'd cpio) or bcd (the module's boot
/// image).
pub fn image_json(path: &Path) -> Result<String> {
    let data = read(path)?;
    let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let mut j =
        serde_json::json!({ "file": name, "size": data.len(), "sha256": zd1_host::hex(&zd1_host::sha256(&data)) });
    match image::identify(&name, &data)? {
        Kind::System { version, stamp } => {
            j["kind"] = "system".into();
            j["version"] = version.into();
            j["stamp"] = stamp.into();
        }
        Kind::Signed { version, built, stamp } => {
            j["kind"] = "signed".into();
            j["version"] = version.into();
            j["built"] = built.into();
            j["stamp"] = stamp.into();
        }
        Kind::Fw { model, bcd_ours, boot, mcu } => {
            j["kind"] = "fw".into();
            j["model"] = image::model_key(model).into();
            j["ours"] = (bcd_ours && mcu.is_some()).into();
            if !boot.is_empty() {
                j["boot"] = boot.into();
            }
            if let Some(i) = mcu {
                j["version"] = i.version.into();
                j["built"] = i.built.into();
            }
        }
        Kind::Bcd { build, ours, boot } => {
            j["kind"] = "bcd".into();
            j["build"] = build.into();
            j["ours"] = ours.into();
            if !boot.is_empty() {
                j["version"] = boot.into(); // the boot image's identity (zd1.boot=): what the State record's `boot` says
            }
        }
        Kind::Backup(b) => {
            j["kind"] = "backup".into();
            j["version"] = b.holds().into();
            j["when"] = b.when.into();
        }
        Kind::Mcu(img) => {
            j["kind"] = "mcu".into();
            if let Some(i) = img.ident() {
                j["version"] = i.version.into();
                j["built"] = i.built.into();
            }
        }
    }
    Ok(j.to_string())
}

/// The release `zd1 upgrade` brings a speaker to, and where its files are: a directory with a release index
/// (`index.json` and the files it names, as the page's `images/` has them: every release, the first the one), image
/// files (one release: each by what it is), or nothing: this checkout's builds, those that exist (what `zd1 install`
/// and `zeppelin web` take).
pub fn release(paths: &[PathBuf]) -> Result<(PathBuf, Vec<Release>)> {
    if let [dir] = paths
        && dir.is_dir()
    {
        let index = read(&dir.join("index.json"))?;
        return Ok((dir.clone(), zd1_host::upgrade::releases(&String::from_utf8_lossy(&index))?));
    }
    let own: Vec<PathBuf> = [
        "emu/img/os/system.cpio.gz",
        "emu/img/system.signed",
        "emu/img/os/os.bcd",
        "mcu/result/zd1.hex",
        "emu/img/zd1l-fw/zd1l.fw",
        "emu/img/a7-fw/a7.fw",
    ]
    .iter()
    .map(|p| repo().join(p))
    .filter(|p| p.exists())
    .collect();
    let mut rel = Release::default();
    for path in if paths.is_empty() { &own } else { paths } {
        let data = read(path)?;
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        // absolute: the release's directory doesn't matter for it
        let file = std::path::absolute(path).unwrap_or_else(|_| path.clone()).display().to_string();
        let image = |version: String, boot: String| {
            Some(Image { file: file.clone(), version, boot, sha256: zd1_host::hex(&zd1_host::sha256(&data)) })
        };
        match image::identify(&name, &data)? {
            Kind::System { version, .. } => {
                rel.version = version.clone();
                rel.system = image(version, String::new());
            }
            Kind::Signed { version, .. } => rel.signed = image(version, String::new()),
            Kind::Bcd { ours: true, boot, .. } => rel.bcd = image(boot, String::new()),
            Kind::Fw { model, bcd_ours: true, boot, mcu: Some(i) } => {
                rel.fw.extend(image(i.version, boot).map(|img| (image::model_key(model).to_string(), img)));
            }
            Kind::Mcu(m) => match m.ident() {
                Some(i) => rel.mcu = image(i.version, String::new()),
                None => {
                    return Err(Error::Failed(format!("{}: not our MCU firmware (no identification)", path.display())));
                }
            },
            _ => return Err(Error::Failed(format!("{}: not an image of a release of ours", path.display()))),
        }
    }
    if rel == Release::default() {
        return Err(Error::Failed(
            "no release: a directory with index.json, image files, or this checkout's builds".into(),
        ));
    }
    Ok((PathBuf::new(), vec![rel]))
}

/// An MCU backup into `to`: that file, or a directory (the backup's own name in it); never over an existing file,
/// which is a way back too.
pub fn save_backup(to: &Path, b: &Backup, ev: &dyn Events) -> Result<()> {
    let path = if to.is_dir() || to.extension().is_none() { to.join(b.file_name()) } else { to.to_path_buf() };
    let fail = |e: std::io::Error| Error::Failed(format!("{}: {e}", path.display()));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(fail)?;
    }
    let tar = b.tar();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, &tar))
        .map_err(fail)?;
    ev.step(&format!(
        "backup of {} in {} (sha {})",
        b.holds(),
        path.display(),
        &zd1_host::hex(&zd1_host::sha256(&b.app))[..16]
    ));
    Ok(())
}

/// Where the unit's MCU backups go: units/<unit>/mcu/dfu-backups (the one unit in units/ unless said).
pub fn backup_dir(unit: Option<PathBuf>) -> Result<PathBuf> {
    let unit = match unit {
        Some(u) => u,
        None => {
            let units: Vec<PathBuf> = std::fs::read_dir(repo().join("units"))
                .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
                .unwrap_or_default();
            match units.as_slice() {
                [u] => u.clone(),
                [] => return Err(Error::Failed("no unit in units/: say where the backup goes with --unit DIR".into())),
                _ => return Err(Error::Failed("several units in units/: say which with --unit DIR".into())),
            }
        }
    };
    Ok(unit.join("mcu/dfu-backups"))
}
