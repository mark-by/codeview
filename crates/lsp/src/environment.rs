use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Путь для поиска сервера, его зависимостей и менеджеров пакетов.
/// Не передаём относительные каталоги: рабочим каталогом станет чужой проект.
pub async fn server_path(preferred: Option<&Path>) -> OsString {
    let mut dirs = Vec::new();
    let mut add = |dir: PathBuf| {
        if dir.is_absolute() && !dirs.contains(&dir) && env::join_paths([&dir]).is_ok() {
            dirs.push(dir);
        }
    };
    if let Some(dir) = preferred {
        add(dir.to_owned());
    }
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        add(dir);
    }
    for (variable, suffix) in [
        ("DOTNET_ROOT", ""),
        ("CARGO_HOME", "bin"),
        ("GOBIN", ""),
        ("NVM_BIN", ""),
        ("VOLTA_HOME", "bin"),
    ] {
        if let Some(dir) = env::var_os(variable) {
            add(PathBuf::from(dir).join(suffix));
        }
    }
    if let Some(home) = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        for suffix in [
            ".dotnet/tools",
            ".dotnet",
            ".local/bin",
            ".cargo/bin",
            "go/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".asdf/shims",
            "bin",
        ] {
            add(home.join(suffix));
        }
        let nvm = env::var_os("NVM_DIR").map_or_else(|| home.join(".nvm"), PathBuf::from);
        if nvm.is_absolute()
            && let Ok(mut entries) = tokio::fs::read_dir(nvm.join("versions/node")).await
        {
            let mut versions = Vec::new();
            while let Ok(Some(entry)) = entries.next_entry().await {
                let name = entry.file_name();
                if let Some(version) = name.to_str().and_then(|s| s.strip_prefix('v'))
                    && let Ok(parts) = version
                        .split('.')
                        .map(str::parse::<u32>)
                        .collect::<Result<Vec<_>, _>>()
                    && parts.len() == 3
                {
                    versions.push((parts, entry.path()));
                }
            }
            versions.sort_unstable();
            for (_, dir) in versions.into_iter().rev() {
                add(dir.join("bin"));
            }
        }
    }
    for dir in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/local/share/dotnet",
        "/opt/homebrew/opt/dotnet/libexec",
        "/usr/local/opt/dotnet/libexec",
        "/usr/local/go/bin",
        "/opt/local/bin",
        "/usr/share/dotnet",
        "/usr/bin",
        "/bin",
    ] {
        add(PathBuf::from(dir));
    }
    env::join_paths(dirs).unwrap_or_default()
}
