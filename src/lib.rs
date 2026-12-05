//! FreeReels — long videos in, vertical clips out.
//!
//! La lógica vive en esta librería y no en el binario, por tres razones
//! concretas:
//!
//! - **Testeable**: los tests de integración (`tests/`) solo pueden importar
//!   una librería, nunca un binario.
//! - **CLI y UI comparten código** sin duplicar el pipeline.
//! - **wasm**: cada módulo de lógica evita I/O directo (habla por traits o por
//!   funciones puras), así una versión web futura no necesita reescribirlos.

pub mod app;
pub mod chatgpt;
pub mod config;
pub mod face;
pub mod ffmpeg;
pub mod log;
pub mod model;
pub mod paths;
pub mod pipeline;
pub mod render;
pub mod select;
pub mod subtitle;
pub mod transcribe;
