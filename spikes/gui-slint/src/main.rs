//! GUI spike with Slint: a toolbar and a scrollable column of rendered pages.
//!
//! With `--bench SECONDS` the view scrolls by itself once all pages are
//! rendered and prints frame-time statistics before exiting.

#[path = "../../shared/spike.rs"]
mod spike;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode,
    VecModel,
};

slint::slint! {
    #[edition = "1.19"]
    import { Button, LineEdit } from "std-widgets.slint";

    export struct Page {
        img: image,
        w: length,
        h: length,
    }

    export component MainWindow inherits Window {
        title: "Blatt GUI-Spike (Slint)";
        preferred-width: 1000px;
        preferred-height: 900px;

        in property <[Page]> pages;
        in-out property <int> rendered;
        in property <length> scroll-y;

        VerticalLayout {
            HorizontalLayout {
                padding: 8px;
                spacing: 8px;
                alignment: start;
                Button { text: "Zoom −"; }
                Button { text: "Zoom +"; }
                Text {
                    text: root.rendered + " von " + root.pages.length + " Seiten gerendert";
                    vertical-alignment: center;
                }
                LineEdit { placeholder-text: "Suchen"; width: 240px; }
            }
            Flickable {
                content-y: -root.scroll-y;
                VerticalLayout {
                    padding: 16px;
                    spacing: 16px;
                    for page in root.pages: HorizontalLayout {
                        alignment: center;
                        Image {
                            source: page.img;
                            width: page.w;
                            height: page.h;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct Status {
    first_frame: bool,
    first_page: bool,
}

fn main() {
    spike::mark_start();
    let args = spike::Args::parse().unwrap_or_else(|e| fail(&e));
    let ui = MainWindow::new().unwrap_or_else(|e| fail(&e.to_string()));

    let weak = ui.as_weak();
    let layout = spike::start_rendering(&args, move |page| {
        // Slint images are not `Send`; the pixels cross threads and become an image on the UI thread.
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &page.rgba,
                page.width,
                page.height,
            );
            let pages = ui.get_pages();
            if let Some(mut row) = pages.row_data(page.index as usize) {
                row.img = Image::from_rgba8(buffer);
                pages.set_row_data(page.index as usize, row);
            }
            ui.set_rendered(ui.get_rendered() + 1);
        });
    })
    .unwrap_or_else(|e| fail(&e));

    let placeholders: Vec<Page> = layout
        .sizes
        .iter()
        .map(|&(w, h)| Page {
            img: Image::default(),
            w: w as f32,
            h: h as f32,
        })
        .collect();
    let page_count = i32::try_from(placeholders.len()).unwrap_or(i32::MAX);
    ui.set_pages(ModelRc::from(Rc::new(VecModel::from(placeholders))));

    let status = Rc::new(RefCell::new(Status::default()));
    let bench = Rc::new(RefCell::new(
        args.bench.map(|b| spike::BenchRun::new(b, args.refresh_hz)),
    ));

    {
        let (weak, status, bench) = (ui.as_weak(), status.clone(), bench.clone());
        // Only GPU renderers report frames; the software renderer runs without statistics.
        let notifier = ui.window().set_rendering_notifier(move |state, _| {
            if !matches!(state, slint::RenderingState::AfterRendering) {
                return;
            }
            let now = Instant::now();
            let mut s = status.borrow_mut();
            if !s.first_frame {
                s.first_frame = true;
                println!("first frame after {:.0} ms", spike::since_start_ms());
            }
            if !s.first_page && weak.upgrade().is_some_and(|ui| ui.get_rendered() > 0) {
                s.first_page = true;
                println!("first page visible after {:.0} ms", spike::since_start_ms());
            }
            if let Some(run) = bench.borrow_mut().as_mut()
                && run.is_running()
            {
                run.stats.record(now);
            }
        });
        if let Err(e) = notifier {
            eprintln!("frame timing unavailable with this renderer: {e:?}");
        }
    }

    // The timer only moves the scroll position; Slint redraws at most once per display refresh.
    let timer = Timer::default();
    if bench.borrow().is_some() {
        let weak = ui.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut guard = bench.borrow_mut();
            let Some(run) = guard.as_mut() else { return };
            match run.tick(Instant::now(), ui.get_rendered() == page_count) {
                spike::Tick::Waiting => {}
                spike::Tick::Scroll(y) => ui.set_scroll_y(y),
                spike::Tick::Done(report) => {
                    println!("slint scroll: {report}");
                    *guard = None;
                    let _ = slint::quit_event_loop();
                }
            }
        });
    }

    ui.run().unwrap_or_else(|e| fail(&e.to_string()));
}

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}
