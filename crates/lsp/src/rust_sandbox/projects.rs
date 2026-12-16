use std::{
    collections::{BTreeSet, HashSet},
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    time::Duration,
};

use ignore::WalkBuilder;
use serde::Deserialize;
use tokio::process::Command;

use super::{LspError, unavailable};

#[derive(Default)]
pub(super) struct Projects {
    pub(super) manifests: BTreeSet<PathBuf>,
    pub(super) outputs: BTreeSet<PathBuf>,
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    target_directory: PathBuf,
    build_directory: Option<PathBuf>,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    manifest_path: PathBuf,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    path: Option<PathBuf>,
}

pub(super) async fn discover(root: &Path, path: &OsStr, home: &Path) -> Result<Projects, LspError> {
    let start = root.to_owned();
    let candidates = tokio::task::spawn_blocking(move || manifests(&start))
        .await
        .map_err(unavailable)?
        .map_err(unavailable)?;
    let mut workspaces = Vec::new();
    let mut known = HashSet::new();
    let mut dependencies = HashSet::new();
    for manifest in candidates {
        if known.contains(&manifest) {
            continue;
        }
        let mut data = metadata(&manifest, path, home).await?;
        index_packages(
            std::mem::take(&mut data.packages),
            &mut known,
            &mut dependencies,
        );
        workspaces.push(data);
    }

    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        let projects = select_projects(&root, workspaces, &dependencies)?;
        prepare_outputs(&root, &projects)?;
        Ok::<_, io::Error>(projects)
    })
    .await
    .map_err(unavailable)?
    .map_err(unavailable)
}

fn index_packages(
    packages: Vec<Package>,
    known: &mut HashSet<PathBuf>,
    dependencies: &mut HashSet<PathBuf>,
) {
    for package in packages {
        known.insert(package.manifest_path);
        dependencies.extend(package.dependencies.into_iter().filter_map(|dep| dep.path));
    }
}

fn manifests(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut walker = WalkBuilder::new(root);
    walker
        .follow_links(false)
        .parents(false)
        .require_git(false)
        .filter_entry(|entry| {
            entry.depth() == 0
                || !matches!(
                    entry.file_name().to_str(),
                    Some("target" | "node_modules" | "vendor")
                )
        });
    for entry in walker.build() {
        let entry = entry.map_err(io::Error::other)?;
        if entry.file_name() == "Cargo.toml" && entry.file_type().is_some_and(|kind| kind.is_file())
        {
            files.push(entry.into_path());
        }
    }
    // Сначала корни: metadata перечисляет участников, им не нужен отдельный процесс.
    files.sort_by_key(|file| file.components().count());
    Ok(files)
}

async fn metadata(manifest: &Path, path: &OsStr, home: &Path) -> Result<Metadata, LspError> {
    let dir = manifest.parent().ok_or(LspError::InvalidRoot)?;
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .args(["-p", r#"(version 1)(allow default)(deny file-write*)(allow file-write* (literal "/dev/null"))"#])
        .args(["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"])
        .env("PATH", path)
        .env("CARGO_HOME", home)
        .current_dir(dir)
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(15), command.output())
        .await
        .map_err(unavailable)?
        .map_err(unavailable)?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(LspError::RustWorkspaceUnavailable {
            message: format!("{}: {reason:.1000}", manifest.display()),
        });
    }
    serde_json::from_slice(&output.stdout).map_err(unavailable)
}

fn select_projects(
    root: &Path,
    workspaces: Vec<Metadata>,
    dependencies: &HashSet<PathBuf>,
) -> io::Result<Projects> {
    let mut projects = Projects::default();
    for data in workspaces {
        let workspace = data.workspace_root;
        // Локальную библиотеку без своего lock-файла сервер уже загрузит через потребителя.
        if workspace != root
            && dependencies.contains(&workspace)
            && !workspace.join("Cargo.lock").try_exists()?
        {
            continue;
        }
        projects.manifests.insert(workspace.join("Cargo.toml"));
        projects.outputs.insert(data.target_directory);
        projects.outputs.extend(data.build_directory);
    }
    if projects.manifests.is_empty() {
        projects.outputs.insert(root.join("target"));
    }
    Ok(projects)
}

fn prepare_outputs(root: &Path, projects: &Projects) -> io::Result<()> {
    for dir in &projects.outputs {
        // Участник может быть открыт отдельно от содержащего его workspace.
        let base = root
            .ancestors()
            .find(|parent| {
                dir == &parent.join("target")
                    && projects.manifests.contains(&parent.join("Cargo.toml"))
            })
            .unwrap_or(root);
        validate_output(base, dir)?;
    }
    if !projects.manifests.is_empty() {
        for dir in &projects.outputs {
            // Иначе Cargo создаёт временную папку рядом с каталогом сборки.
            fs::create_dir_all(dir)?;
        }
    }
    Ok(())
}

fn validate_output(root: &Path, dir: &Path) -> io::Result<()> {
    let invalid = || {
        io::Error::other(format!(
            "Недопустимый каталог сборки Cargo: {}",
            dir.display()
        ))
    };
    let relative = dir.strip_prefix(root).map_err(|_| invalid())?;
    if dir == root || dir.join("Cargo.toml").exists() {
        return Err(invalid());
    }
    let mut current = root.to_owned();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        current.push(name);
        if current.is_symlink() || matches!(name.to_str(), Some(".git" | ".cargo")) {
            return Err(invalid());
        }
    }
    if !is_output(dir)? {
        return Err(invalid());
    }
    Ok(())
}

fn is_output(dir: &Path) -> io::Result<bool> {
    if dir.ends_with("target") || !dir.try_exists()? || dir.join("CACHEDIR.TAG").is_file() {
        return Ok(true);
    }
    // У заранее созданного каталога Cargo может не быть CACHEDIR.TAG.
    for entry in fs::read_dir(dir)? {
        if !matches!(
            entry?.file_name().to_str(),
            Some("debug" | "release" | ".rustc_info.json" | "tmp")
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}
