//! cc-local-proxy: routes Claude Code requests by model-name prefix. See `openspec/` for the
//! behaviour and `README.md` for how to use it.

pub mod adapters;
pub mod cli;
pub mod config;
pub mod keys;
pub mod log;
pub mod router;
pub mod server;
