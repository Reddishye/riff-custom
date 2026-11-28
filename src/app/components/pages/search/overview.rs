//! The top of the combined search results, as in Spotify: a large "top
//! result" card next to the first few songs. Side by side when wide, stacked
//! when narrow (a FlowBox wraps them).

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use riff_api::models::SearchResults;
use riff_core::load;

use crate::app::components::utils::format_duration;
use crate::app::models::{Track, TrackExt};

use super::SearchResultsModel;

const TOP_SONGS: usize = 4;
const TOP_ART_SIZE: i32 = 104;
const SONG_ART_SIZE: i32 = 44;

enum TopResult {
    Artist {
        id: String,
        name: String,
        image: Option<String>,
    },
    Track(Box<Track>),
}

/// The artist wins when its name matches the query, as an exact search for
/// an artist usually means them; otherwise the first song.
fn pick_top(results: &SearchResults, query: &str) -> Option<TopResult> {
    let query = query.trim().to_lowercase();
    let artist = results.artists.items.first().filter(|artist| {
        let name = artist.name.to_lowercase();
        !query.is_empty() && (name == query || name.starts_with(&query) || query.starts_with(&name))
    });
    if let Some(artist) = artist {
        return Some(TopResult::Artist {
            id: artist.rri.id.clone(),
            name: artist.name.clone(),
            image: artist.art.best_for_width(TOP_ART_SIZE as u32).map(str::to_owned),
        });
    }
    if let Some(track) = results.tracks.items.first() {
        return Some(TopResult::Track(Box::new(track.clone())));
    }
    results.artists.items.first().map(|artist| TopResult::Artist {
        id: artist.rri.id.clone(),
        name: artist.name.clone(),
        image: artist.art.best_for_width(TOP_ART_SIZE as u32).map(str::to_owned),
    })
}

fn section_title(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["title-2", "search-section-title"])
        .build()
}

fn load_art(model: &SearchResultsModel, picture: &gtk::Picture, url: Option<String>, size: i32) {
    let Some(url) = url else {
        picture.add_css_class("missing-art");
        return;
    };
    let api = model.app_model().api();
    let picture = picture.downgrade();
    glib::spawn_future_local(async move {
        let texture = api.load_image(&url, size, size, load::visible()).await;
        if let (Some(picture), Some(texture)) = (picture.upgrade(), texture) {
            picture.set_paintable(Some(&texture));
        }
    });
}

fn art(size: i32, round: bool) -> gtk::Picture {
    gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .width_request(size)
        .height_request(size)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .overflow(gtk::Overflow::Hidden)
        .can_shrink(true)
        .css_classes([if round {
            "search-art--round"
        } else {
            "search-art"
        }])
        .build()
}

pub struct SearchOverview {
    root: gtk::FlowBox,
    top_slot: gtk::Box,
    songs: gtk::ListBox,
    songs_box: gtk::Box,
    model: Rc<SearchResultsModel>,
}

impl SearchOverview {
    pub fn new(model: Rc<SearchResultsModel>) -> Self {
        let root = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(2)
            .min_children_per_line(1)
            .homogeneous(true)
            .column_spacing(24)
            .row_spacing(24)
            .css_classes(["search-overview"])
            .build();

        let top_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
        top_box.append(&section_title(&gettext("Top Result")));
        let top_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        top_box.append(&top_slot);

        let songs_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
        songs_box.append(&section_title(&gettext("Songs")));
        let songs = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["search-songs"])
            .build();
        songs_box.append(&songs);

        root.append(&top_box);
        root.append(&songs_box);
        // Flowbox children must not take focus or highlight as a whole.
        let mut child = root.first_child();
        while let Some(widget) = child {
            widget.set_focusable(false);
            child = widget.next_sibling();
        }

        let model_for_rows = Rc::downgrade(&model);
        songs.connect_row_activated(move |_, row| {
            let Some(model) = model_for_rows.upgrade() else { return };
            let index = row.index();
            let track = model.get_results().and_then(|results| {
                results.tracks.items.get(index as usize).cloned()
            });
            if let Some(track) = track {
                model.open_track(track);
            }
        });

        Self {
            root,
            top_slot,
            songs,
            songs_box,
            model,
        }
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    pub fn clear(&self) {
        while let Some(child) = self.top_slot.first_child() {
            self.top_slot.remove(&child);
        }
        self.songs.remove_all();
        self.root.set_visible(false);
    }

    pub fn update(&self, query: &str) {
        self.clear();
        let Some(results) = self.model.get_results() else {
            return;
        };
        let top = pick_top(&results, query);
        let tracks: Vec<Track> = results.tracks.items.iter().take(TOP_SONGS).cloned().collect();
        drop(results);

        if let Some(top) = top {
            self.top_slot.append(&self.top_card(top));
        }
        for track in &tracks {
            self.songs.append(&self.song_row(track));
        }
        self.songs_box.set_visible(!tracks.is_empty());
        self.root.set_visible(self.top_slot.first_child().is_some() || !tracks.is_empty());
    }

    fn top_card(&self, top: TopResult) -> gtk::Button {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let (picture, title, kind, subtitle) = match &top {
            TopResult::Artist { name, image, .. } => {
                let picture = art(TOP_ART_SIZE, true);
                load_art(&self.model, &picture, image.clone(), TOP_ART_SIZE);
                (picture, name.clone(), gettext("Artist"), String::new())
            }
            TopResult::Track(track) => {
                let picture = art(TOP_ART_SIZE, false);
                let url = track.art.best_for_width(TOP_ART_SIZE as u32).map(str::to_owned);
                load_art(&self.model, &picture, url, TOP_ART_SIZE);
                (picture, track.title.clone(), gettext("Song"), track.artists_name())
            }
        };
        picture.set_margin_bottom(10);
        body.append(&picture);

        let title_label = gtk::Label::builder()
            .label(&title)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-1", "search-top-title"])
            .build();
        body.append(&title_label);

        let meta = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if !subtitle.is_empty() {
            meta.append(
                &gtk::Label::builder()
                    .label(&subtitle)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        meta.append(
            &gtk::Label::builder()
                .label(&kind)
                .css_classes(["search-kind-chip"])
                .build(),
        );
        body.append(&meta);

        let button = gtk::Button::builder()
            .child(&body)
            .css_classes(["search-top-result"])
            .build();
        let model = Rc::downgrade(&self.model);
        button.connect_clicked(move |_| {
            let Some(model) = model.upgrade() else { return };
            match &top {
                TopResult::Artist { id, .. } => model.open_artist(id.clone()),
                TopResult::Track(track) => model.open_track((**track).clone()),
            }
        });
        button
    }

    fn song_row(&self, track: &Track) -> gtk::ListBoxRow {
        let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let picture = art(SONG_ART_SIZE, false);
        let url = track.art.best_for_width(SONG_ART_SIZE as u32).map(str::to_owned);
        load_art(&self.model, &picture, url, SONG_ART_SIZE);
        row_box.append(&picture);

        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        labels.set_hexpand(true);
        labels.set_valign(gtk::Align::Center);
        labels.append(
            &gtk::Label::builder()
                .label(&track.title)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["search-song-title"])
                .build(),
        );
        labels.append(
            &gtk::Label::builder()
                .label(track.artists_name())
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        row_box.append(&labels);
        row_box.append(
            &gtk::Label::builder()
                .label(format_duration(track.duration_ms as f64))
                .css_classes(["dim-label", "numeric"])
                .build(),
        );

        gtk::ListBoxRow::builder()
            .child(&row_box)
            .activatable(true)
            .css_classes(["search-song"])
            .build()
    }
}
