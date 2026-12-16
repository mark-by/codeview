impl crate::app::git_lines::Repository {
    pub(crate) fn run_fixture_command(path: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=CodeView",
                "-c",
                "user.email=fixture@example.test",
            ])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .current_dir(path)
            .output()
            .expect("run Git fixture command");
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    }
}
