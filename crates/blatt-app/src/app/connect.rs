//! Creates the window and connects its callbacks with the application.

use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use blatt_view::{Point, Rect};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, RenderingState, Timer, VecModel};

use super::arrange::show_arrangement;
use super::links::Links;
use super::recent::RecentFiles;
use super::save::Next;
use super::{APP, App, view, with_app};
use crate::address;
use crate::backlog::Backlog;
use crate::copy::{self, Copier};
use crate::document::{self, Inbox, Outbox};
use crate::fields::Spot;
use crate::highlights::Highlights;
use crate::history::History;
use crate::keys::{Command, ListKey, Modifiers};
use crate::marks::Ink;
use crate::openings::Openings;
use crate::page_turns::PageTurns;
use crate::scroll::Scroller;
use crate::selection::{MarkedPages, Selector};
use crate::settings::Settings;
use crate::sidebar::Sidebar;
use crate::tiles::TileList;
use crate::zoom::WheelZoom;
use crate::{MainWindow, PointedAt};

/// Creates the window, connects it and stores the application for [`with_app`].
///
/// `loading` names a document that is already being opened, with number 0.
///
/// # Errors
///
/// Returns an error if there is no way to show a window.
pub fn create(
    settings: Settings,
    history: History,
    outbox: Outbox,
    inbox: Inbox,
    loading: Option<&Path>,
) -> Result<MainWindow, slint::PlatformError> {
    let ui = MainWindow::new()?;
    let window = ui.window();
    let (width, height) = settings.window;
    window.set_size(slint::LogicalSize::new(width, height));
    window.set_maximized(settings.maximized);

    let tiles = TileList::new();
    let pages = Rc::new(VecModel::default());
    ui.set_tiles(tiles.images());
    ui.set_tile_areas(tiles.areas());
    ui.set_pages(ModelRc::from(pages.clone()));
    let mark_frames = Rc::new(VecModel::default());
    ui.set_mark_frames(ModelRc::from(mark_frames.clone()));
    let field_spots = Rc::new(VecModel::default());
    ui.set_field_spots(ModelRc::from(field_spots.clone()));
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_sidebar_open(settings.sidebar_open);
    ui.set_sidebar_tab(settings.sidebar_tab.into());
    ui.set_sidebar_width(settings.sidebar_width);
    show_arrangement(&ui, settings.arrangement);
    ui.set_can_print(cfg!(windows));
    if let Some(path) = loading {
        ui.set_loading(document::display_name(path).into());
        ui.set_starting(true);
    }

    connect(&ui);
    let frames_announced = window
        .set_rendering_notifier(|state, _api| match state {
            // The very first frame is drawn into the hidden window, without a redraw event.
            RenderingState::RenderingSetup => with_app(App::before_frame),
            #[cfg(feature = "bench")]
            RenderingState::AfterRendering => with_app(|app| app.after_frame(_api)),
            _ => {}
        })
        .is_ok();

    let app = App {
        ui: ui.as_weak(),
        outbox,
        inbox,
        openings: Openings::default(),
        document: None,
        backlog: Backlog::default(),
        zoom: settings.zoom,
        view: view(settings.view.0, settings.view.1, settings.device_scale),
        scroller: Scroller::default(),
        wheel_zoom: WheelZoom::default(),
        page_turns: PageTurns::default(),
        arranged: None,
        tiles,
        pages,
        highlights: Highlights::new(&ui),
        search: None,
        search_from: None,
        sidebar: Sidebar::new(&ui),
        matches_tab: Default::default(),
        selector: Selector::default(),
        marked: MarkedPages::default(),
        mouse: None,
        selection_changed: false,
        copier: Copier::new(copy::system_clipboard()),
        copying: None,
        links: Links::default(),
        editing: Default::default(),
        marking: Default::default(),
        filling: Default::default(),
        field_spots,
        mark_frames,
        selected_pages: Default::default(),
        drag: None,
        saving: Default::default(),
        opener: address::system_opener(),
        notice: Timer::default(),
        news: false,
        navigation_asked: false,
        reads_ahead: false,
        last_view: Rect::default(),
        is_resting: false,
        rest: Timer::default(),
        wanted_texts: Vec::new(),
        text_version: 0,
        origin: Point::default(),
        settings,
        animation: Timer::default(),
        last_step: Instant::now(),
        frames_announced,
        recent: RecentFiles::new(&ui, history),
        failed: None,
        file_dialog: None,
        #[cfg(windows)]
        printing: None,
        #[cfg(feature = "bench")]
        bench: None,
        #[cfg(feature = "pixel-check")]
        check: None,
    };
    app.inbox.start();
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    Ok(ui)
}

/// Returns whether nothing is going on that has to be done before the program ends.
///
/// If there is, the program ends by itself afterwards, unless the user changes their mind.
fn may_quit() -> bool {
    let mut may_quit = true;
    with_app(|app| {
        may_quit = app.may_leave(Next::Quit);
        #[cfg(windows)]
        {
            may_quit = may_quit && app.may_quit();
        }
    });
    may_quit
}

fn connect(ui: &MainWindow) {
    ui.on_run(|action| with_app(|app| app.run(action.into())));
    ui.on_quit(|| {
        if may_quit() {
            let _ = slint::quit_event_loop();
        }
    });
    ui.window().on_close_requested(|| {
        if may_quit() {
            CloseRequestResponse::HideWindow
        } else {
            CloseRequestResponse::KeepWindowShown
        }
    });
    // Only now, because hardly anybody looks at them.
    let window = ui.as_weak();
    ui.on_show_licenses(move || {
        if let Some(ui) = window.upgrade() {
            ui.set_licenses(crate::licenses::lines());
        }
    });
    #[cfg(windows)]
    ui.on_cancel_printing(|| with_app(App::cancel_printing));
    ui.on_try_password(|password| with_app(|app| app.try_password(&password)));
    ui.on_cancel_password(|| with_app(App::cancel_password));
    ui.on_answer(|answer| with_app(|app| app.answer(answer)));
    ui.on_dismiss_error(|| with_app(|app| app.show_error("", "")));
    ui.on_remove_failed(|| with_app(App::remove_failed));
    ui.on_open_recent(|row| with_app(|app| app.open_recent(row as usize)));
    ui.on_remove_recent(|row| with_app(|app| app.remove_recent(row as usize)));
    ui.on_clear_recent(|| with_app(App::clear_recent));
    ui.on_go_to(|text| with_app(|app| app.go_to(&text)));
    ui.on_view_changed(|| with_app(App::view_changed));
    ui.on_wheel(|dx, dy, x, y, ctrl, shift| {
        with_app(|app| app.wheel((dx, dy), (x, y), ctrl, shift));
    });
    ui.on_scroll_to_x(|position| with_app(|app| app.scroll_bar(Some(position), None)));
    ui.on_scroll_to_y(|position| with_app(|app| app.scroll_bar(None, Some(position))));
    ui.on_press(|x, y, shift, ctrl| with_app(|app| app.press((x, y), shift, ctrl)));
    ui.on_drag(|x, y| with_app(|app| app.drag((x, y))));
    ui.on_release(|| with_app(App::release));
    ui.on_cancel_press(|| with_app(App::cancel_press));
    ui.on_pointed_at(|x, y, _, _, _| {
        let mut found = PointedAt::Nothing;
        with_app(|app| found = app.pointed_at((x, y)));
        found
    });
    ui.on_hover(|x, y| with_app(|app| app.hover((x, y))));
    ui.on_leave_view(|| with_app(App::leave_view));
    ui.on_pick_swatch(|nth| {
        if let Some(ink) = Ink::ALL.get(nth as usize) {
            with_app(|app| app.pick_ink(*ink));
        }
    });
    ui.on_card_typed(|text| with_app(|app| app.typed(&text)));
    ui.on_write(|| with_app(App::enter));
    ui.on_finish_writing(|| with_app(App::finish_writing));
    ui.on_close_card(|| with_app(App::close_card));
    ui.on_step_field(|is_forward| {
        let mut is_there = false;
        with_app(|app| is_there = app.step_field(is_forward));
        is_there
    });
    let spot = |field: i32, widget: i32| Spot {
        field: field as u32,
        widget: widget as u32,
    };
    ui.on_use_field(move |field, place| with_app(|app| app.use_field(spot(field, place))));
    ui.on_set_field(move |field, place, text| {
        with_app(|app| app.set_field(spot(field, place), &text));
    });
    ui.on_field_typed(|text, cursor| {
        with_app(|app| app.field_typed(&text, cursor.max(0) as usize));
    });
    ui.on_field_moved(|anchor, cursor| {
        with_app(|app| app.field_moved(anchor.max(0) as usize, cursor.max(0) as usize));
    });
    ui.on_field_key(|text, ctrl, shift, alt| {
        let mut is_taken = false;
        with_app(|app| is_taken = app.field_key(&text, ctrl, shift, alt));
        is_taken
    });
    ui.on_choose(|nth| with_app(|app| app.choose(nth.max(0) as usize)));
    ui.on_copy_link_address(|| with_app(App::copy_address));
    ui.on_find_edited(|text| with_app(|app| app.find_typed(&text)));
    ui.on_find_step(|by| with_app(|app| app.find_step(by)));
    ui.on_find_closed(|| with_app(App::close_search));
    ui.on_show_matches(|shown| with_app(|app| app.show_matches(shown)));
    ui.on_open_match(|row| with_app(|app| app.open_match(row)));
    ui.on_point_at_match(|row, is_there| with_app(|app| app.point_at_match(row, is_there)));
    ui.on_sidebar_changed(|| with_app(App::view_changed));
    ui.on_list_wheel(|dy| with_app(|app| app.list_wheel(dy)));
    ui.on_list_scroll_to(|position| with_app(|app| app.list_scroll_bar(position)));
    ui.on_open_entry(|entry| with_app(|app| app.go_to_entry(entry as u32)));
    ui.on_toggle_entry(|entry| with_app(|app| app.toggle_entry(entry as u32)));
    ui.on_open_page(|page| with_app(|app| app.open_thumb(page as u32)));
    ui.on_press_thumbs(|x, y| with_app(|app| app.press_thumbs((x, y))));
    ui.on_drag_thumbs(|x, y| with_app(|app| app.drag_thumbs((x, y))));
    ui.on_release_thumbs(|x, y, ctrl, shift| {
        with_app(|app| app.release_thumbs((x, y), ctrl, shift));
    });
    ui.on_cancel_drag(|| {
        with_app(|app| {
            app.cancel_drag();
        });
    });
    ui.on_thumb_at(|x, y| {
        let mut page = None;
        with_app(|app| page = app.thumb_at((x, y)));
        page.map_or(-1, |page| page as i32)
    });
    ui.on_point_at_page(|page| with_app(|app| app.point_at_thumb(page as u32)));
    ui.on_select_pages(|| with_app(App::select_all_pages));
    ui.on_list_key(|text, ctrl, shift| {
        let mut is_taken = false;
        if let Some(key) = ListKey::from_key(&text, ctrl) {
            with_app(|app| is_taken = app.list_key(key, ctrl, shift));
        }
        is_taken
    });
    let weak = ui.as_weak();
    ui.on_key(move |text, ctrl, shift, alt| {
        let Some(command) = Command::from_key(&text, Modifiers { ctrl, shift, alt }) else {
            return false;
        };
        // The first five move the focus or call back, which the busy application would miss.
        match (command, weak.upgrade()) {
            (Command::EnterPage, Some(ui)) => ui.invoke_edit_page(),
            (Command::Find, Some(ui)) if ui.get_has_document() => ui.invoke_open_find(),
            (Command::ListMatches, Some(ui)) if ui.get_has_document() => ui.invoke_list_matches(),
            (Command::Leave, Some(ui)) => {
                let mut done = false;
                // The list of matches is a part of the search.
                let in_search = ui.get_find_focused() || ui.get_matches_focused();
                with_app(|app| done = app.leave(in_search));
                if !done {
                    ui.invoke_close_find();
                }
            }
            (Command::ToggleSidebar, Some(ui)) => ui.invoke_toggle_sidebar(),
            (Command::FindNext | Command::FindPrevious, Some(ui))
                if ui.get_has_document() && !ui.get_find_open() =>
            {
                ui.invoke_open_find();
            }
            _ => with_app(|app| app.run(command)),
        }
        true
    });

    // Slint 1.19 offers no file drop on Windows, but the window library below it does.
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        let hovering = match event {
            WindowEvent::RedrawRequested => {
                with_app(App::before_frame);
                return EventResult::Propagate;
            }
            WindowEvent::HoveredFile(_) => true,
            WindowEvent::HoveredFileCancelled => false,
            WindowEvent::DroppedFile(path) => {
                with_app(|app| app.open(path.clone()));
                false
            }
            _ => return EventResult::Propagate,
        };
        if let Some(ui) = weak.upgrade() {
            ui.set_dragging_file(hovering);
        }
        EventResult::Propagate
    });
}
