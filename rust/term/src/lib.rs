//! What two terminal frontends share. Draws words, and owns no screen: where a thing
//! goes and what it looks like around the edges is each frontend's own.

pub mod ask;
pub mod call;
pub mod ink;
pub mod input;
pub mod keys;
pub mod launch;
pub mod live;
pub mod markdown;
pub mod page;
pub mod picture;
pub mod text;
#[cfg(target_os = "windows")]
pub mod winpaste;

pub use call::Opened;
