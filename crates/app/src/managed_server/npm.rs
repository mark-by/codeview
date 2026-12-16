use std::path::Path;

use anyhow::Result;

use super::{Installer, process};

impl Installer<'_> {
    pub(super) async fn npm(&self, staging: &Path, args: &[&str]) -> Result<()> {
        self.check_cancelled()?;
        let mut command = process::isolated(self.npm, staging, None).await?;
        command
            .env("NPM_CONFIG_USERCONFIG", staging.join("user.npmrc"))
            .env("NPM_CONFIG_GLOBALCONFIG", staging.join("global.npmrc"))
            .env("NPM_CONFIG_CACHE", staging.join("cache"))
            .args(args)
            .args([
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--no-update-notifier",
                "--registry=https://registry.npmjs.org/",
                "--prefix",
            ])
            .arg(staging);
        process::run(command, staging, &self.cancel).await
    }
}
