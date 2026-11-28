use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::{
    context_menu::build_context_menu, navigation_panel_row::NavigationPanelRow,
    NavigationPanelDestination, NavigationPanelItem, NavigationPanelModel, LIBRARY_SECTION,
    PINNED_SECTION, SAVED_PLAYLISTS_SECTION,
};
use crate::app::components::shell::now_playing_card::NowPlayingCardComponent;
use crate::app::components::PlaylistDialog;
use crate::app::state::{HomePage, LibraryFields, PlaybackFields, Route, Transition};
use crate::app::{AppEvent, Component, EventListener};

pub struct NavigationPanel {
    listbox: gtk::ListBox,
    now_playing: NowPlayingCardComponent,
    /// The library sections as chips, with the page each opens.
    chips: Vec<(gtk::Button, HomePage)>,
    list_store: gio::ListStore,
    model: Rc<NavigationPanelModel>,
    _context_menu: gtk::PopoverMenu,
    num_fixed_entries: u32,
}

impl NavigationPanel {
    pub fn new(
        listbox: gtk::ListBox,
        model: Rc<NavigationPanelModel>,
        now_playing: NowPlayingCardComponent,
    ) -> Self {
        // Now Playing and the library sections live above the list (the
        // card and chips); the list holds pins and playlists.
        let list_store = gio::ListStore::new::<NavigationPanelItem>();
        list_store.append(&NavigationPanelItem::playlists_section());

        let weak_model = Rc::downgrade(&model);
        listbox.bind_model(Some(&list_store), move |obj| {
            let item = obj.downcast_ref::<NavigationPanelItem>().unwrap();
            if item.navigatable() {
                let row = Self::make_navigatable(item);
                let cover = item.image();
                if let (false, Some(model)) = (cover.is_empty(), weak_model.upgrade()) {
                    if let Some(row) = row.downcast_ref::<NavigationPanelRow>() {
                        model.load_cover(cover, row);
                    }
                }
                row
            } else {
                match item.id().as_str() {
                    SAVED_PLAYLISTS_SECTION => {
                        Self::make_section_label(item, weak_model.upgrade().as_ref())
                    }
                    PINNED_SECTION | LIBRARY_SECTION => Self::make_section_label(item, None),
                    _ => unimplemented!(),
                }
            }
        });

        listbox.connect_row_activated(clone!(
            #[weak]
            model,
            move |listbox, row| {
                if let Some(row) = row.downcast_ref::<NavigationPanelRow>() {
                    if let Some(dest) = row.item().destination() {
                        let split = listbox
                            .ancestor(libadwaita::OverlaySplitView::static_type())
                            .and_downcast::<libadwaita::OverlaySplitView>();
                        if let Some(split) = split.filter(|s| s.is_collapsed()) {
                            split.set_show_sidebar(false);
                        }
                        model.navigate(dest);
                    }
                }
            }
        ));

        let context_menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        let navigation_panel_box = listbox
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_then(|sw| sw.parent())
            .and_downcast::<gtk::Box>()
            .unwrap();
        context_menu.set_parent(&navigation_panel_box);

        let chips = Self::build_chips(&model);
        let top = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .css_classes(["sidebar-top"])
            .build();
        top.append(now_playing.widget());
        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(6)
            .column_homogeneous(true)
            .build();
        for (i, (chip, _)) in chips.iter().enumerate() {
            grid.attach(chip, (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
        top.append(&grid);
        // Below the header bar, above the scrolling list.
        let header = navigation_panel_box.first_child();
        navigation_panel_box.insert_child_after(&top, header.as_ref());
        context_menu.set_has_arrow(false);

        let context_row: Rc<RefCell<Option<NavigationPanelRow>>> = Default::default();

        context_menu.connect_closed(clone!(
            #[strong]
            context_row,
            move |_| {
                if let Some(row) = context_row.borrow_mut().take() {
                    row.unset_state_flags(gtk::StateFlags::SELECTED);
                }
            }
        ));

        let show_context_menu = clone!(
            #[weak]
            listbox,
            #[weak]
            model,
            #[weak]
            context_menu,
            #[strong]
            context_row,
            move |x: f64, y: f64| {
                let Some(row) = listbox.row_at_y(y as i32) else {
                    return;
                };
                let Some(row) = row.downcast_ref::<NavigationPanelRow>() else {
                    return;
                };
                let Some((prefix, actions, menu)) = row
                    .item()
                    .destination()
                    .and_then(|destination| build_context_menu(&destination, &model))
                else {
                    return;
                };

                row.set_state_flags(gtk::StateFlags::SELECTED, false);
                context_row.replace(Some(row.clone()));

                context_menu.insert_action_group(prefix, Some(&actions));
                context_menu.set_menu_model(Some(&menu));

                let popover_parent = context_menu.parent().unwrap();
                let translated = listbox
                    .compute_point(
                        &popover_parent,
                        &gtk::graphene::Point::new(x as f32, y as f32),
                    )
                    .unwrap_or_else(|| gtk::graphene::Point::new(x as f32, y as f32));
                let rect = gdk::Rectangle::new(translated.x() as i32, translated.y() as i32, 1, 1);
                context_menu.set_pointing_to(Some(&rect));
                context_menu.popup();
            }
        );

        let right_click = gtk::GestureClick::new();
        right_click.set_button(3);
        right_click.connect_pressed(clone!(
            #[strong]
            show_context_menu,
            move |_, _, x, y| {
                show_context_menu(x, y);
            }
        ));
        listbox.add_controller(right_click);

        let long_press = gtk::GestureLongPress::new();
        long_press.set_touch_only(false);
        long_press.connect_pressed(clone!(
            #[strong]
            show_context_menu,
            move |_, x, y| {
                show_context_menu(x, y);
            }
        ));
        listbox.add_controller(long_press);

        let num_fixed_entries = list_store.n_items();

        model.apply_navigation_panel_items(&list_store, num_fixed_entries);

        let panel = Self {
            listbox,
            now_playing,
            chips,
            list_store,
            model,
            _context_menu: context_menu,
            num_fixed_entries,
        };
        panel.update_playing();
        // The app opens on a library section without a transition event.
        if let Some(page) = panel.model.current_home_page() {
            panel.select_home_page(page);
        }
        panel
    }

    fn build_chips(model: &Rc<NavigationPanelModel>) -> Vec<(gtk::Button, HomePage)> {
        [
            NavigationPanelDestination::SavedArtists,
            NavigationPanelDestination::Library,
            NavigationPanelDestination::SavedPlaylists,
            NavigationPanelDestination::SavedTracks,
        ]
        .iter()
        .filter_map(|destination| {
            let page = destination.home_page()?;
            let content = libadwaita::ButtonContent::builder()
                .icon_name(destination.icon())
                .label(destination.title())
                .halign(gtk::Align::Start)
                .build();
            let chip = gtk::Button::builder()
                .child(&content)
                .tooltip_text(destination.title())
                .css_classes(["nav-chip"])
                .build();
            chip.connect_clicked(clone!(
                #[weak]
                model,
                move |chip| {
                    let split = chip
                        .ancestor(libadwaita::OverlaySplitView::static_type())
                        .and_downcast::<libadwaita::OverlaySplitView>();
                    if let Some(split) = split.filter(|s| s.is_collapsed()) {
                        split.set_show_sidebar(false);
                    }
                    model.navigate(NavigationPanelDestination::from_home_page(page));
                }
            ));
            Some((chip, page))
        })
        .collect()
    }

    fn make_navigatable(item: &NavigationPanelItem) -> gtk::Widget {
        let row = NavigationPanelRow::new(item.clone());
        row.set_selectable(false);
        row.upcast()
    }

    fn make_section_label(
        item: &NavigationPanelItem,
        create_playlist: Option<&Rc<NavigationPanelModel>>,
    ) -> gtk::Widget {
        let label = gtk::Label::builder()
            .label(item.title())
            .xalign(0.0)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&label);

        if let Some(model) = create_playlist {
            let button = gtk::Button::builder()
                .icon_name("list-add-symbolic")
                .tooltip_text(gettext("New Playlist"))
                .valign(gtk::Align::Center)
                .build();
            button.add_css_class("flat");
            button.add_css_class("dim-label");
            button.connect_clicked(clone!(
                #[weak]
                model,
                move |button| {
                    let dialog = PlaylistDialog::new();
                    dialog.connect_save(clone!(
                        #[weak]
                        model,
                        #[upgrade_or_else]
                        || tokio::sync::oneshot::channel().1,
                        move |playlist| model.create_new_playlist(playlist)
                    ));
                    dialog.present(Some(button));
                }
            ));
            content.append(&button);
        }

        let row = gtk::ListBoxRow::builder()
            .activatable(false)
            .selectable(false)
            .focusable(false)
            .sensitive(create_playlist.is_some())
            .child(&content)
            .build();
        row.add_css_class("navigation-section");
        row.upcast()
    }

    fn update_playing(&self) {
        if self.model.is_playing() {
            self.listbox.remove_css_class("now-playing--idle");
        } else {
            self.listbox.add_css_class("now-playing--idle");
        }
    }

    fn select_home_page(&self, page: HomePage) {
        for (chip, chip_page) in &self.chips {
            if *chip_page == page {
                chip.add_css_class("nav-chip--active");
            } else {
                chip.remove_css_class("nav-chip--active");
            }
        }
        let index = (0..self.list_store.n_items()).find(|&i| {
            self.list_store
                .item(i)
                .and_downcast::<NavigationPanelItem>()
                .and_then(|item| item.destination())
                .and_then(|dest| dest.home_page())
                == Some(page)
        });
        let row = index.and_then(|i| self.listbox.row_at_index(i as i32));
        if let Some(row) = row {
            self.listbox.select_row(Some(&row));
        }
    }

    fn update_playlists_in_navigation_panel(&self) {
        self.model
            .apply_navigation_panel_items(&self.list_store, self.num_fixed_entries);
    }
}

impl Component for NavigationPanel {
    fn get_root_widget(&self) -> &gtk::Widget {
        self.listbox.upcast_ref()
    }
}

impl EventListener for NavigationPanel {
    fn on_event(&mut self, event: &AppEvent) {
        self.now_playing.on_event(event);
        if event.library_changed(LibraryFields::PLAYLISTS | LibraryFields::PINS) {
            self.update_playlists_in_navigation_panel();
        }
        if let Some(Transition {
            to: Route::Home(page),
            ..
        }) = event.transition()
        {
            self.select_home_page(*page);
        }
        if event.playback().is_some_and(|p| {
            p.changed
                .intersects(PlaybackFields::STATUS | PlaybackFields::TRACK)
        }) {
            self.update_playing();
        }
    }
}
