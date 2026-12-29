//! What macOS knows: one module per subject. Each can `read` it now and `watch` for changes, which
//! arrive as events; nothing here asks on a timer except `stats`.

pub mod audio;
pub mod banners;
pub mod bluetooth;
pub mod cover;
pub mod input;
pub mod menubar;
pub mod net;
pub mod power;
pub mod spaces;
pub mod stats;
pub mod wifi;
