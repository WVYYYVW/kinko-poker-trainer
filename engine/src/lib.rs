//! KINKO の計算エンジン。外部のソルバーやデータには依存しない。
pub mod cards;
pub mod game;
mod simd;
pub mod tree;
pub mod icm;
pub mod preflop;
pub mod progress;
pub mod play;
mod multi;
pub mod explain;
pub mod table;
pub mod persona;
pub mod quiz;
