//! Запуск тестов GPUI на macOS.

use std::{fmt::Display, process::ExitCode};

/// Применяет фильтры из командной строки и возвращает код выхода теста.
pub fn run<E: Display + 'static>(name: &str, test: fn() -> Result<(), E>) -> ExitCode {
    let mut args = libtest_mimic::Arguments::from_args();
    // GPUI на macOS требует, чтобы тест выполнялся в главном потоке.
    args.test_threads = Some(1);
    let trial = libtest_mimic::Trial::test(name, move || {
        test().map_err(|error| format!("{error:#}").into())
    });
    libtest_mimic::run(&args, vec![trial]).exit_code()
}
