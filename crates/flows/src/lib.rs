//! Workflows: a blueprint is a graph of nodes that pass named fields to each other; each launch of
//! a blueprint is a run. A run never waits for the user and never fails: it does what its nodes
//! say until its last node, or until the user stops it.

pub mod agent;
pub mod blueprint;
pub mod check;
pub mod claude;
pub mod codex;
pub mod engine;
pub mod event;
pub mod exec;
mod files;
pub mod git;
mod graph;
pub mod helper;
pub mod launch;
pub mod lock;
pub mod legacy;
pub mod notify;
pub mod opencode;
pub mod runs;
pub mod schedule;
pub mod service;
pub mod shell;
pub mod step;
pub mod stop;
pub mod store;
pub mod tool;
