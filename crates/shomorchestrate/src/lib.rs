//! Synchronous pipelines: clipped context, retries, shomagent steps.
//!
//! CLI binary: `shomorchestrate` (symlink `shomorc`). SINE calls
//! [`runner::write_from_sine_args`] then optionally [`runner::run_pipeline`].

pub mod context;
pub mod listing;
pub mod paths;
pub mod pipeline;
pub mod retry;
pub mod runner;

pub use context::{clip, new_rows};
pub use listing::{format_list, list_pipeline_info, PipelineInfo, ScheduleLink};
pub use paths::{engram_shomorc_dir, list_pipelines, search_dirs, user_shomorc_dir};
pub use pipeline::{
    bind_command, format_check, from_parts, load_file, parse_toml, resolve_pipeline, save_file,
    to_toml, validate, Pipeline, Step, StepKind,
};
pub use runner::{
    parse_attached_member_id, run_named, run_pipeline, write_from_sine_args, RunResult, Verdict,
};
