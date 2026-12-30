//! Sandcore's instance manager. Decisions (configuration, budgets, unit arguments, options, grid)
//! are plain functions; `launcher`, `systemd` and `gpu` are the only modules that ask the system.
pub mod app;
pub mod budget;
pub mod config;
pub mod gpu;
pub mod grid;
pub mod launcher;
pub mod options;
pub mod systemd;

/// Every failure is a sentence for the person at the terminal.
pub type Result<T> = std::result::Result<T, String>;
