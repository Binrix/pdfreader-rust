//! GUI spike with iced: a toolbar and a scrollable column of rendered pages.
//!
//! With `--bench SECONDS` the view scrolls by itself once all pages are
//! rendered and prints frame-time statistics before exiting.

#[path = "../../shared/spike.rs"]
mod spike;

use std::sync::Mutex;
use std::time::Instant;

use iced::widget::operation::{AbsoluteOffset, scroll_to};
use iced::widget::{Id, button, column, container, image, row, scrollable, text, text_input};
use iced::{Center, Element, Fill, Length, Subscription, Task};

// Pages arrive on the render thread; the UI drains this on every frame.
static INBOX: Mutex<Vec<spike::PageImage>> = Mutex::new(Vec::new());
const PAGES: &str = "pages";

fn main() -> iced::Result {
    spike::mark_start();
    let args = spike::Args::parse().unwrap_or_else(|e| fail(&e));
    let layout = spike::start_rendering(&args, |page| {
        INBOX.lock().expect("inbox poisoned").push(page);
    })
    .unwrap_or_else(|e| fail(&e));

    // iced calls the boot function through `Fn`, so the one-time state moves out of a slot.
    let boot = Mutex::new(Some((args, layout)));
    iced::application(
        move || {
            let (args, layout) = boot
                .lock()
                .expect("boot poisoned")
                .take()
                .expect("boot runs once");
            App::new(args, layout)
        },
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .title("Blatt GUI-Spike (iced)")
    .window_size((1000.0, 900.0))
    .run()
}

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}

struct App {
    sizes: Vec<(u32, u32)>,
    pages: Vec<Option<image::Handle>>,
    rendered: usize,
    search: String,
    bench: Option<spike::BenchRun>,
    first_frame: bool,
    first_page: bool,
}

#[derive(Debug, Clone)]
enum Message {
    Frame(Instant),
    Search(String),
    Zoom,
}

impl App {
    fn new(args: spike::Args, layout: spike::Layout) -> Self {
        let bench = args.bench.map(|b| spike::BenchRun::new(b, args.refresh_hz));
        Self {
            pages: vec![None; layout.sizes.len()],
            sizes: layout.sizes,
            rendered: 0,
            search: String::new(),
            bench,
            first_frame: false,
            first_page: false,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Frame(now) => self.frame(now),
            Message::Search(s) => {
                self.search = s;
                Task::none()
            }
            Message::Zoom => Task::none(),
        }
    }

    fn frame(&mut self, now: Instant) -> Task<Message> {
        if !self.first_frame {
            self.first_frame = true;
            println!("first frame after {:.0} ms", spike::since_start_ms());
        }
        // Page 0 was handed to the renderer in the previous update, so this frame shows it.
        if !self.first_page && self.pages.first().is_some_and(Option::is_some) {
            self.first_page = true;
            println!("first page visible after {:.0} ms", spike::since_start_ms());
        }
        for page in INBOX.lock().expect("inbox poisoned").drain(..) {
            let handle = image::Handle::from_rgba(page.width, page.height, page.rgba);
            self.pages[page.index as usize] = Some(handle);
            self.rendered += 1;
        }

        let ready = self.rendered == self.pages.len();
        let Some(bench) = &mut self.bench else {
            return Task::none();
        };
        if bench.is_running() {
            bench.stats.record(now);
        }
        match bench.tick(now, ready) {
            spike::Tick::Waiting => Task::none(),
            spike::Tick::Scroll(y) => scroll_to(Id::new(PAGES), AbsoluteOffset { x: 0.0, y }),
            spike::Tick::Done(report) => {
                println!("iced scroll: {report}");
                iced::exit()
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let toolbar = row![
            button("Zoom −").on_press(Message::Zoom),
            button("Zoom +").on_press(Message::Zoom),
            text(format!(
                "{} von {} Seiten gerendert",
                self.rendered,
                self.pages.len()
            )),
            text_input("Suchen", &self.search)
                .on_input(Message::Search)
                .width(240),
        ]
        .spacing(8)
        .padding(8)
        .align_y(Center);

        let pages = column(self.sizes.iter().zip(&self.pages).map(|(&(w, h), page)| {
            let (w, h) = (Length::Fixed(w as f32), Length::Fixed(h as f32));
            match page {
                Some(handle) => image(handle.clone()).width(w).height(h).into(),
                None => container(text("…")).width(w).height(h).center(Fill).into(),
            }
        }))
        .spacing(16)
        .padding(16)
        .align_x(Center)
        .width(Fill);

        column![
            toolbar,
            scrollable(pages)
                .id(Id::new(PAGES))
                .width(Fill)
                .height(Fill)
        ]
        .into()
    }

    fn subscription(&self) -> Subscription<Message> {
        iced::window::frames().map(Message::Frame)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn report_counts_missed_frames() {
        let mut stats = super::spike::FrameStats::default();
        let t0 = std::time::Instant::now();
        for ms in [0u64, 8, 16, 41] {
            stats.record(t0 + std::time::Duration::from_millis(ms));
        }
        let report = stats.report(120.0);
        assert!(report.contains("frames 3"), "{report}");
        assert!(report.contains("missed 1"), "{report}");
    }
}
