//! The decoders compared: the benchmark's (`main.rs`).

pub mod jxr;

/// Every error of the benchmark.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
