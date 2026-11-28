//! Full-window, Spicy Lyrics-style synced lyrics.

mod background;
mod component;
mod line;
mod lyrica;
mod view;

pub use component::LyricsComponent;
pub use view::LyricsView;

use glib::prelude::*;

pub fn expose_widgets() {
    view::LyricsView::static_type();
}
