//! The links of a page, ready to be asked for with every movement of the mouse.

use blatt_text::{Link, Point, Rect, Step, Target};

use crate::address::{self, Address, Refusal};
use crate::outline::Place;

/// What a click on a link does.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    /// Goes to a place in the document.
    Place(Place),
    /// Turns to another page.
    Step(Step),
    /// Opens an address outside of the program.
    Address(Address),
    /// Nothing but telling why.
    Blocked(Blocked),
}

/// A link that is not followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// The address as it can be shown, and what is wrong with it.
    Address(String, Refusal),
    Launch,
    OtherDocument,
    Script,
    Unsupported,
}

impl Goal {
    /// Works out what to do about `target` in a document of `page_count` pages.
    fn new(target: Target, page_count: usize) -> Option<Self> {
        Some(match target {
            Target::Dest(dest) => Self::Place(Place::new(&dest, page_count)?),
            Target::Step(step) => Self::Step(step),
            Target::Uri(uri) => match Address::new(&uri) {
                Ok(address) => Self::Address(address),
                Err(e) => Self::Blocked(Blocked::Address(address::harmless(&uri), e)),
            },
            Target::Action(kind) => Self::Blocked(match kind.as_str() {
                "Launch" => Blocked::Launch,
                "GoToR" | "GoToE" => Blocked::OtherDocument,
                "JavaScript" => Blocked::Script,
                _ => Blocked::Unsupported,
            }),
        })
    }

    /// Returns what the user should know before clicking; empty for a place in the document.
    pub fn shown(&self) -> String {
        match self {
            Self::Place(_) | Self::Step(_) => String::new(),
            Self::Address(address) => address.shown(),
            Self::Blocked(Blocked::Address(address, _)) => format!("Blocked: {address}"),
            Self::Blocked(_) => "Blocked link".into(),
        }
    }

    fn size(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Address(address) => address.as_str().len(),
                Self::Blocked(Blocked::Address(address, _)) => address.len(),
                Self::Place(_) | Self::Step(_) | Self::Blocked(_) => 0,
            }
    }
}

impl Blocked {
    /// Returns the message for a click on such a link.
    pub fn reason(&self) -> String {
        let reason = match self {
            Self::Address(_, refusal) => &refusal.to_string(),
            Self::Launch => "it would start a program or open a file",
            Self::OtherDocument => "it leads to another document",
            Self::Script => "it would run a script",
            Self::Unsupported => "Blatt does not support what it asks for",
        };
        format!("This link was not opened: {reason}")
    }
}

/// Returns where a step from `page` leads in a document of `count` pages, if it has such a page.
pub fn page_after(step: Step, page: u32, count: usize) -> Option<u32> {
    let last = (count as u32).checked_sub(1)?;
    match step {
        Step::Next => (page < last).then_some(page + 1),
        Step::Previous => page.checked_sub(1),
        Step::First => Some(0),
        Step::Last => Some(last),
    }
}

/// The links of one page.
#[derive(Debug, Default)]
pub struct PageLinks {
    /// Where the links can be clicked, each with the number of its link; the topmost one last.
    areas: Vec<(Rect, u32)>,
    goals: Vec<Goal>,
}

impl PageLinks {
    /// Prepares the links of a page in a document of `page_count` pages.
    pub fn new(links: Vec<Link>, page_count: usize) -> Self {
        let mut out = Self::default();
        for link in links {
            if let Some(goal) = Goal::new(link.target, page_count) {
                let number = out.goals.len() as u32;
                out.areas
                    .extend(link.areas.into_iter().map(|area| (area, number)));
                out.goals.push(goal);
            }
        }
        out.areas.shrink_to_fit();
        out.goals.shrink_to_fit();
        out
    }

    /// Returns the number of the topmost link at `p` among those that lead somewhere, which
    /// `leads` tells.
    pub fn at(&self, p: Point, leads: impl Fn(&Goal) -> bool) -> Option<u32> {
        let mut from_top = self.areas.iter().rev();
        let found = from_top.find(|(area, link)| {
            // Few areas are at one place, so this asks for few of them.
            area.contains(p) && self.goal(*link).is_some_and(&leads)
        });
        found.map(|(_, link)| *link)
    }

    /// Returns what the link of this number does.
    pub fn goal(&self, link: u32) -> Option<&Goal> {
        self.goals.get(link as usize)
    }

    /// Returns the memory taken besides this structure itself, in bytes.
    pub fn size(&self) -> usize {
        let areas = self.areas.len() * size_of::<(Rect, u32)>();
        areas + self.goals.iter().map(Goal::size).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use blatt_text::{Destination, Fit};

    use super::*;

    fn dest(page: usize) -> Target {
        Target::Dest(Destination {
            page,
            at: Some(Point { x: 3.0, y: 4.0 }),
            fit: Fit::Page,
        })
    }

    /// A link that covers columns `from` to `to` in the first 10 points of the page.
    fn link(from: f32, to: f32, target: Target) -> Link {
        let area = |y0| Rect {
            x0: from,
            y0,
            x1: to,
            y1: y0 + 10.0,
        };
        Link {
            areas: vec![area(0.0), area(20.0)],
            target,
        }
    }

    #[test]
    fn the_topmost_link_counts() {
        let uri = |uri: &str| Target::Uri(uri.into());
        let links = PageLinks::new(
            vec![
                link(0.0, 50.0, dest(1)),
                link(40.0, 90.0, uri("https://example.org/")),
                link(45.0, 48.0, dest(9)),
            ],
            2,
        );
        let find = |x, y, leads: fn(&Goal) -> bool| {
            let link = links.at(Point { x, y }, leads);
            link.and_then(|link| links.goal(link))
        };
        let at = |x, y| find(x, y, |_| true);
        let place = Goal::Place(Place {
            page: 1,
            at: Some((3.0, 4.0)),
        });
        assert_eq!(at(10.0, 5.0), Some(&place));
        assert_eq!(at(10.0, 25.0), Some(&place));
        // The link to a page that does not exist does not cover the one below it.
        let web = Goal::Address(Address::new("https://example.org/").unwrap());
        assert_eq!(at(46.0, 5.0), Some(&web));
        assert_eq!((at(10.0, 15.0), at(95.0, 5.0)), (None, None));
        // Neither does one whose page has been deleted meanwhile.
        let is_place = |goal: &Goal| matches!(goal, Goal::Place(_));
        assert_eq!(find(46.0, 5.0, is_place), Some(&place));
        assert_eq!(find(60.0, 5.0, is_place), None);
        assert!(links.size() > PageLinks::default().size());
    }

    #[test]
    fn steps_lead_as_far_as_there_are_pages() {
        let from = |page| {
            let steps = [Step::Next, Step::Previous, Step::First, Step::Last];
            steps.map(|step| page_after(step, page, 3))
        };
        assert_eq!(from(0), [Some(1), None, Some(0), Some(2)]);
        assert_eq!(from(2), [None, Some(1), Some(0), Some(2)]);
        assert_eq!(page_after(Step::First, 0, 0), None);
    }

    #[test]
    fn what_could_do_harm_is_blocked_and_explained() {
        let goal = |target| Goal::new(target, 1).unwrap();
        for (target, shown, reason) in [
            (
                Target::Uri("file:///C:/x".into()),
                "Blocked: file:///C:/x",
                "“file:”",
            ),
            (Target::Action("Launch".into()), "Blocked link", "program"),
            (Target::Action("GoToR".into()), "Blocked link", "document"),
            (
                Target::Action("JavaScript".into()),
                "Blocked link",
                "script",
            ),
            (Target::Action("Print".into()), "Blocked link", "support"),
        ] {
            let goal = goal(target);
            assert_eq!(goal.shown(), shown);
            let Goal::Blocked(blocked) = goal else {
                panic!("{goal:?}");
            };
            assert!(blocked.reason().contains(reason), "{}", blocked.reason());
        }
        assert_eq!(goal(dest(0)).shown(), "");
    }
}
