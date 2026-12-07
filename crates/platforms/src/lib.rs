//! Platform delivery contracts.
//!
//! Ports the transport-independent pieces of upstream `gateway/platforms/`: the Markdown-aware
//! message chunker behind `BasePlatformAdapter.truncate_message`. Transport adapters, delivery
//! ledgers and the inbound router remain recorded gaps.

pub mod chunking;
