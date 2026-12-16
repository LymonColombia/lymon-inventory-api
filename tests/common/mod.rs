//! Helpers shared by every test target. Each target pulls this in with
//! `#[path = "../common/mod.rs"] mod common;`, so not every helper is used by
//! every target.
#![allow(dead_code)]

pub mod fixtures;
pub mod http;
pub mod mocks;
