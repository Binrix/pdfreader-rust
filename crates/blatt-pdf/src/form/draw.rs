//! Draws the pictures of fields, so that every reader shows the same.

use std::collections::BTreeMap;

use super::face::Face;
use super::layout::{BOX, Layout, Letter};
use super::style::{BorderKind, Style};
use super::{Field, FieldKind, FieldValue, Form};
use crate::write;

/// What is behind the selected options of a list: the color that Acrobat takes.
const SELECTED: [f32; 3] = [0.6, 0.757, 0.855];
/// Lighter and darker sides of borders that look raised or lowered.
const LIGHT: f32 = 1.0;
const MIDDLE: f32 = 0.75;
const DARK: f32 = 0.5;
/// How far a quarter of a circle is drawn by one curve, in shares of its radius.
const ARC: f32 = 0.5523;
/// How much of a box its tick takes.
const TICK: f32 = 0.8;

/// A picture of a widget.
#[derive(Debug, Clone, Default)]
pub struct Drawing {
    pub content: Vec<u8>,
    /// Places in the form of the fonts that it uses. They are called `F0`, `F1` and so on.
    pub fonts: BTreeMap<usize, usize>,
    /// Whether it has boxes in place of characters that no font has.
    pub has_boxes: bool,
}

/// What writes the operators of a picture.
#[derive(Default)]
struct Pen {
    out: Vec<u8>,
}

impl Pen {
    /// Writes numbers and then the operator that they are for.
    fn op(&mut self, numbers: impl IntoIterator<Item = f32>, operator: &str) {
        for number in numbers {
            write::decimal(&mut self.out, f64::from(number));
        }
        self.out.push(b' ');
        self.out.extend(operator.as_bytes());
        self.out.push(b'\n');
    }

    /// Sets the color for areas, or the one for lines.
    fn color(&mut self, color: &[f32], is_line: bool) {
        let operator = match (color.len(), is_line) {
            (1, false) => "g",
            (1, true) => "G",
            (3, false) => "rg",
            (3, true) => "RG",
            (4, false) => "k",
            (4, true) => "K",
            _ => return,
        };
        self.op(color.iter().copied(), operator);
    }

    fn path(&mut self, points: &[[f32; 2]]) {
        for (nth, point) in points.iter().enumerate() {
            self.op(*point, if nth == 0 { "m" } else { "l" });
        }
    }

    fn circle(&mut self, [x, y]: [f32; 2], radius: f32) {
        let arm = radius * ARC;
        self.op([x + radius, y], "m");
        // Around the four quarters.
        for (from, to) in [
            ([1.0, 0.0], [0.0, 1.0]),
            ([0.0, 1.0], [-1.0, 0.0]),
            ([-1.0, 0.0], [0.0, -1.0]),
            ([0.0, -1.0], [1.0, 0.0]),
        ] {
            let at = |on: [f32; 2], along: [f32; 2]| {
                [
                    x + on[0] * radius + along[0] * arm,
                    y + on[1] * radius + along[1] * arm,
                ]
            };
            let (first, second) = (at(from, to), at(to, from));
            let end = at(to, [0.0, 0.0]);
            self.op([first, second, end].into_iter().flatten(), "c");
        }
    }
}

impl Form {
    /// Draws a widget of a field as it is with this value. `moved` is how far its text has been
    /// scrolled, which only the window wants to have drawn.
    pub(super) fn drawing(
        &self,
        field: &Field,
        widget: usize,
        value: &FieldValue,
        moved: [f32; 2],
    ) -> Option<Drawing> {
        let style = &field.widgets.get(widget)?.style;
        let mut drawing = Drawing::default();
        let mut pen = Pen::default();
        let is_round = matches!(field.kind, FieldKind::Radio { .. })
            && matches!(style.caption.as_str(), "" | "l");
        match is_round {
            true => round_box(&mut pen, style),
            false => square_box(&mut pen, style),
        }
        match &field.kind {
            FieldKind::CheckBox | FieldKind::Radio { .. } => {
                if field.is_on(widget, value) {
                    let usual = if is_round { 'l' } else { '4' };
                    let sign = style.caption.chars().next().unwrap_or(usual);
                    self.tick(&mut pen, &mut drawing, style, [sign, usual]);
                }
            }
            FieldKind::List { .. } => {
                if let FieldValue::Options { chosen, top } = value {
                    self.rows(&mut pen, &mut drawing, field, style, chosen, *top);
                }
            }
            FieldKind::Signature => return None,
            kind => {
                let text = match kind {
                    FieldKind::PushButton => style.caption.as_str().into(),
                    _ => field.shown(value),
                };
                if let FieldKind::Text {
                    is_comb: true,
                    max_len: Some(cells),
                    ..
                } = kind
                {
                    cells_between(&mut pen, style, *cells);
                }
                let layout = self.layout_in(field, style, &text);
                let letters = layout
                    .lines
                    .iter()
                    .map(|line| (line.baseline, &line.letters[..]));
                self.text(
                    &mut pen,
                    &mut drawing,
                    field,
                    style,
                    layout.size,
                    letters,
                    moved,
                );
            }
        }
        drawing.content = pen.out;
        Some(drawing)
    }

    fn layout_in(&self, field: &Field, style: &Style, text: &str) -> Layout {
        match field.kind {
            FieldKind::PushButton => {
                let style = Style {
                    align: super::style::Align::Center,
                    ..style.clone()
                };
                Layout::new(field, &style, &self.faces(field, &style), text)
            }
            _ => Layout::new(field, style, &self.faces(field, style), text),
        }
    }

    /// Writes lines of text in the inside of the box.
    #[expect(clippy::too_many_arguments, reason = "all of it is about one text")]
    fn text<'l>(
        &self,
        pen: &mut Pen,
        drawing: &mut Drawing,
        field: &Field,
        style: &Style,
        size: f32,
        lines: impl Iterator<Item = (f32, &'l [Letter])>,
        [right, up]: [f32; 2],
    ) {
        let lines: Vec<_> = lines.filter(|(_, letters)| !letters.is_empty()).collect();
        // That is how readers know which part of the picture is the value.
        pen.out.extend(b"/Tx BMC\n");
        if !lines.is_empty() {
            let edge = style
                .frame()
                .max(1.0)
                .min(style.width / 2.0)
                .min(style.height / 2.0);
            let (width, height) = (style.width - 2.0 * edge, style.height - 2.0 * edge);
            pen.out.extend(b"q\n");
            pen.op([edge, edge, width, height], "re");
            pen.out.extend(b"W n\nBT\n");
            pen.out.extend(style.ink.as_bytes());
            pen.out.push(b'\n');
            let fonts: Vec<usize> = field.fonts(style).collect();
            let faces = self.faces(field, style);
            let mut boxes = Vec::new();
            let mut face = None;
            let mut at = [0.0, 0.0];
            for (baseline, letters) in lines {
                for run in runs(letters, &faces, size) {
                    let to = [run[0].x + right, baseline + up];
                    let Some(nth) = run[0].face else {
                        boxes.push(to);
                        continue;
                    };
                    if face != Some(nth) {
                        face = Some(nth);
                        drawing.fonts.insert(nth, fonts[nth]);
                        pen.out.extend(format!("/F{nth} ").as_bytes());
                        pen.op([size], "Tf");
                    }
                    pen.op([to[0] - at[0], to[1] - at[1]], "Td");
                    at = to;
                    let text = run.iter().flat_map(|letter| faces[nth].code(letter.c));
                    let text = text.copied();
                    write::string(&mut pen.out, &text.collect::<Vec<u8>>());
                    pen.out.extend(b" Tj\n");
                }
            }
            pen.out.extend(b"ET\n");
            drawing.has_boxes |= !boxes.is_empty();
            for [x, y] in boxes {
                // As high as a letter, with a thin line around.
                let (x, width, height) = (x + 0.06 * size, (BOX - 0.12) * size, 0.66 * size);
                let line = 0.05 * size;
                pen.op([x, y, width, height], "re");
                let inside = [x + line, y + line, width - 2.0 * line, height - 2.0 * line];
                pen.op(inside, "re");
                pen.op([], "f*");
            }
            pen.out.extend(b"Q\n");
        }
        pen.out.extend(b"EMC\n");
    }

    /// Draws the sign of a button that is switched on in the middle of its box: the first of `signs`
    /// that there is.
    fn tick(&self, pen: &mut Pen, drawing: &mut Drawing, style: &Style, signs: [char; 2]) {
        let face = &self.faces[style.font];
        let room = style.width.min(style.height) - 2.0 * style.frame();
        let found = signs
            .into_iter()
            .find_map(|sign| Some((sign, face.sign(sign)?)));
        let Some((sign, [left, bottom, right, top])) = found else {
            return;
        };
        let size = match style.size {
            0.0 => room * TICK / (top - bottom).max(right - left).max(0.1),
            size => size,
        };
        let x = (style.width - (left + right) * size) / 2.0;
        let y = (style.height - (bottom + top) * size) / 2.0;
        drawing.fonts.insert(0, style.font);
        pen.out.extend(b"q\nBT\n");
        pen.out.extend(style.ink.as_bytes());
        pen.out.extend(b"\n/F0 ");
        pen.op([size], "Tf");
        pen.op([x, y], "Td");
        // The font has no letters, and forms name its signs by what their codes mean elsewhere.
        write::string(&mut pen.out, sign.to_string().as_bytes());
        pen.out.extend(b" Tj\nET\nQ\n");
    }

    /// Writes the options of a list, from the one at the `top`.
    fn rows(
        &self,
        pen: &mut Pen,
        drawing: &mut Drawing,
        field: &Field,
        style: &Style,
        chosen: &[u32],
        top: u32,
    ) {
        let rows = self.list_rows(field, style);
        let edge = style.frame().max(1.0);
        let in_view = rows.in_view(top);
        pen.out.extend(b"q\n");
        let inside = [
            edge,
            edge,
            style.width - 2.0 * edge,
            style.height - 2.0 * edge,
        ];
        pen.op(inside, "re");
        pen.out.extend(b"W n\n");
        for nth in in_view.clone().filter(|nth| chosen.contains(nth)) {
            let [left, bottom, right, top] = rows.area(nth, top);
            pen.color(&SELECTED, false);
            pen.op([left, bottom, right - left, top - bottom], "re");
            pen.op([], "f");
        }
        pen.out.extend(b"Q\n");
        let options = field.kind.options();
        let lines: Vec<(f32, Vec<Letter>)> = in_view
            .filter_map(|nth| {
                let label = &options.get(nth as usize)?.label;
                let faces = self.faces(field, style);
                let layout = Layout::new(field, &rows.style, &faces, label);
                let line = layout.lines.into_iter().next()?;
                let [_, bottom, _, _] = rows.area(nth, top);
                Some((bottom + line.baseline, line.letters))
            })
            .collect();
        let lines = lines
            .iter()
            .map(|(baseline, letters)| (*baseline, &letters[..]));
        self.text(pen, drawing, field, style, rows.size, lines, [0.0; 2]);
    }

    /// Returns where the options of a list are.
    pub fn rows_of(&self, id: super::FieldId, widget: usize) -> Option<Rows> {
        let field = self.field(id).filter(|_| self.has_faces())?;
        matches!(field.kind, FieldKind::List { .. }).then_some(())?;
        Some(self.list_rows(field, &field.widgets.get(widget)?.style))
    }

    fn list_rows(&self, field: &Field, style: &Style) -> Rows {
        let size = if style.size > 0.0 { style.size } else { 12.0 };
        let face = &self.faces[style.font];
        let edge = style.frame().max(1.0);
        let height = face.line().max(0.8) * size;
        Rows {
            size,
            count: field.kind.options().len() as u32,
            sides: [edge, style.width - edge],
            top: style.height - edge,
            room: style.height - 2.0 * edge,
            height,
            // Each of them is like a field of one line.
            style: Style {
                size,
                height,
                border: Vec::new(),
                ..style.clone()
            },
        }
    }
}

/// Where the options of a list are in its box.
#[derive(Debug, Clone)]
pub struct Rows {
    size: f32,
    count: u32,
    /// Left and right.
    sides: [f32; 2],
    top: f32,
    room: f32,
    pub height: f32,
    style: Style,
}

impl Rows {
    /// Returns how many of them can be seen as a whole, which is at least one.
    pub fn whole(&self) -> u32 {
        ((self.room + 0.1) / self.height).floor().max(1.0) as u32
    }

    fn in_view(&self, top: u32) -> std::ops::Range<u32> {
        let most = (self.room / self.height).ceil() as u32;
        top.min(self.count)..self.count.min(top.saturating_add(most))
    }

    /// Returns left, bottom, right and top side of an option if the list begins with `top`.
    pub fn area(&self, nth: u32, top: u32) -> [f32; 4] {
        let upper = self.top - (nth as f32 - top as f32) * self.height;
        [self.sides[0], upper - self.height, self.sides[1], upper]
    }

    /// Returns which option is at this height.
    pub fn at(&self, y: f32, top: u32) -> Option<u32> {
        let nth = ((self.top - y) / self.height).floor();
        let nth = top + (nth >= 0.0).then_some(nth as u32)?;
        self.in_view(top).contains(&nth).then_some(nth)
    }

    /// Returns where the list has to begin to show an option, if it begins with `top` now.
    pub fn scrolled(&self, nth: u32, top: u32) -> u32 {
        let least = (nth + 1).saturating_sub(self.whole());
        top.clamp(least.min(nth), nth)
    }

    /// Returns the last option that the list can begin with.
    pub fn last_top(&self) -> u32 {
        self.count.saturating_sub(self.whole())
    }
}

/// Cuts the letters of a line into pieces that can be written in one go: with the same font, and
/// each of them where the one before it ends.
fn runs<'l>(
    letters: &'l [Letter],
    faces: &[&Face],
    size: f32,
) -> impl Iterator<Item = &'l [Letter]> {
    letters.chunk_by(move |a, b| {
        let Some(face) = a.face.filter(|_| a.face == b.face) else {
            return false;
        };
        let end = a.x + faces[face].width(a.c) * size;
        (end - b.x).abs() < 0.001 * size.max(1.0)
    })
}

/// Draws background and border.
fn square_box(pen: &mut Pen, style: &Style) {
    let (width, height, line) = (style.width, style.height, style.border_width);
    if !style.background.is_empty() {
        pen.color(&style.background, false);
        pen.op([0.0, 0.0, width, height], "re");
        pen.op([], "f");
    }
    if style.border.is_empty() || line <= 0.0 {
        return;
    }
    if let Some([upper, lower]) = match style.border_kind {
        BorderKind::Beveled => Some([LIGHT, DARK]),
        BorderKind::Inset => Some([DARK, MIDDLE]),
        _ => None,
    } {
        // Two corners, each with a light or a dark side along the inside of the border.
        let (near, far) = (line, 2.0 * line);
        pen.color(&[upper], false);
        pen.path(&[
            [near, near],
            [near, height - near],
            [width - near, height - near],
            [width - far, height - far],
            [far, height - far],
            [far, far],
        ]);
        pen.op([], "f");
        pen.color(&[lower], false);
        pen.path(&[
            [width - near, height - near],
            [width - near, near],
            [near, near],
            [far, far],
            [width - far, far],
            [width - far, height - far],
        ]);
        pen.op([], "f");
    }
    pen.out.extend(b"q\n");
    pen.color(&style.border, true);
    pen.op([line], "w");
    let half = line / 2.0;
    if style.border_kind == BorderKind::Underline {
        pen.path(&[[0.0, half], [width, half]]);
    } else {
        if style.border_kind == BorderKind::Dashed {
            dashes(pen, style);
        }
        pen.op([half, half, width - line, height - line], "re");
    }
    pen.op([], "S");
    pen.out.extend(b"Q\n");
}

/// Draws background and border of a round button.
fn round_box(pen: &mut Pen, style: &Style) {
    let middle = [style.width / 2.0, style.height / 2.0];
    let radius = style.width.min(style.height) / 2.0;
    if !style.background.is_empty() {
        pen.color(&style.background, false);
        pen.circle(middle, radius);
        pen.op([], "f");
    }
    if !style.border.is_empty() && style.border_width > 0.0 {
        pen.out.extend(b"q\n");
        pen.color(&style.border, true);
        pen.op([style.border_width], "w");
        if style.border_kind == BorderKind::Dashed {
            dashes(pen, style);
        }
        pen.circle(middle, radius - style.border_width / 2.0);
        pen.op([], "s");
        pen.out.extend(b"Q\n");
    }
}

fn dashes(pen: &mut Pen, style: &Style) {
    pen.out.push(b'[');
    for dash in &style.dashes {
        write::decimal(&mut pen.out, f64::from(*dash));
    }
    pen.out.extend(b"]0 d\n");
}

/// Draws the lines between the cells of a field that has one for each character.
fn cells_between(pen: &mut Pen, style: &Style, cells: u32) {
    /// More than that are no cells that somebody could see.
    const MOST: u32 = 500;
    if style.border.is_empty() || style.border_width <= 0.0 || cells > MOST {
        return;
    }
    pen.out.extend(b"q\n");
    pen.color(&style.border, true);
    pen.op([style.border_width], "w");
    for nth in 1..cells {
        let x = style.width * nth as f32 / cells as f32;
        pen.path(&[[x, 0.0], [x, style.height]]);
    }
    pen.op([], "S");
    pen.out.extend(b"Q\n");
}
