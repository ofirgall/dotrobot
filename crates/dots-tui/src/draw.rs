//! Drawing: the header, the drill-down columns, the status bar and the footer. Every clickable
//! region goes into the hit table as it is drawn.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthChar;

use crate::app::{App, Column, Mode};
use crate::hit::Hit;
use crate::keymap::Action;
use crate::model::{Line, Load, Pane, Span};
use crate::nav::Node;
use crate::theme::{Tok, ellipsis};

/// Columns for a terminal width (design D3).
pub fn column_count(width: u16) -> usize {
    match width {
        w if w >= 140 => 4,
        w if w >= 100 => 3,
        w if w >= 60 => 2,
        _ => 1,
    }
}

/// Fit `text` into `w` cells, ending with `…` when cut.
pub fn fit(text: &str, w: usize, ascii: bool) -> String {
    if unicode_width::UnicodeWidthStr::width(text) <= w {
        return text.to_string();
    }
    let ell = ellipsis(ascii);
    let ew = ell.chars().count();
    if w <= ew {
        return ell.chars().take(w).collect();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let cw = c.width().unwrap_or(0);
        if used + cw > w - ew {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.push_str(ell);
    out
}

/// Write text at (x, y), at most `max` cells; returns the x after it.
fn put(buf: &mut Buffer, x: u16, y: u16, max: usize, text: &str, style: Style) -> u16 {
    if max == 0 {
        return x;
    }
    // A no-break space keeps words together when wrapping; it draws as a space.
    let (nx, _) = if text.contains('\u{a0}') {
        buf.set_stringn(x, y, text.replace('\u{a0}', " "), max, style)
    } else {
        buf.set_stringn(x, y, text, max, style)
    };
    nx
}

/// Word-wrap a line into lines of at most `w` cells.
pub fn wrap(line: &Line, w: usize) -> Vec<Line> {
    if w == 0 {
        return vec![line.clone()];
    }
    let mut out: Vec<Line> = vec![Line::default()];
    let mut used = 0usize;
    for span in &line.spans {
        // Words with their trailing spaces, so spacing survives.
        let mut words: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut in_space = false;
        for c in span.text.chars() {
            if c == ' ' {
                in_space = true;
            } else if in_space {
                words.push(std::mem::take(&mut cur));
                in_space = false;
            }
            cur.push(c);
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        for word in words {
            let mut word = word;
            loop {
                let ww = unicode_width::UnicodeWidthStr::width(word.trim_end());
                if used + ww <= w {
                    used += unicode_width::UnicodeWidthStr::width(word.as_str());
                    out.last_mut().expect("a line").spans.push(Span {
                        text: word,
                        ..span.clone()
                    });
                    break;
                }
                if used > 0 {
                    out.push(Line::default());
                    used = 0;
                    word = word.trim_start().to_string();
                    continue;
                }
                // A word longer than the line: cut it.
                let mut head = String::new();
                let mut hw = 0;
                let mut rest = String::new();
                for c in word.chars() {
                    let cw = c.width().unwrap_or(0);
                    if hw + cw > w || !rest.is_empty() {
                        rest.push(c);
                    } else {
                        head.push(c);
                        hw += cw;
                    }
                }
                out.last_mut().expect("a line").spans.push(Span {
                    text: head,
                    ..span.clone()
                });
                out.push(Line::default());
                word = rest;
                if word.is_empty() {
                    break;
                }
            }
        }
    }
    out
}

/// The gap between cells.
const GAP: usize = 2;

/// Fit a section's cell widths into `inner`. The last cell takes whatever is left of the line,
/// so it is cut first; then the trailing leading cells give way, right to left, down to
/// nothing (a hidden cell takes no gap); the first two (the state and the name) only shrink when
/// nothing else is left, and never below a few cells. `reserve` keeps room for the last cell
/// (rows that wrap it).
pub fn fit_cells(ws: &mut [usize], shorts: &[usize], inner: usize, reserve: usize, symbols: bool) {
    let n = ws.len();
    if n < 2 {
        return;
    }
    let lead = n - 1;
    let used = |ws: &[usize]| -> usize {
        let shown = ws[..lead].iter().filter(|w| **w > 0).count();
        ws[..lead].iter().sum::<usize>() + GAP * shown
    };
    let budget = inner.saturating_sub(reserve);
    // Cells with a shorter form take it first (a run's time without its date).
    for j in 0..lead {
        let over = used(ws).saturating_sub(budget);
        if over == 0 {
            return;
        }
        if let Some(&min) = shorts.get(j)
            && min < ws[j]
        {
            ws[j] -= over.min(ws[j] - min);
        }
    }
    // Trailing leading cells go first, right to left.
    for j in (2..lead).rev() {
        let over = used(ws).saturating_sub(budget);
        if over == 0 {
            return;
        }
        if over >= ws[j] {
            ws[j] = 0;
        } else {
            ws[j] -= over;
            if ws[j] < 6 {
                ws[j] = 0;
            }
        }
    }
    // Then a state cell, to its symbol alone (`symbols`); then the name and the state, down
    // to a floor.
    if lead >= 2 && used(ws) > budget {
        // The name gives up its tail first (down to a readable width), so states stay words.
        let over = used(ws) - budget;
        let floor = 16.min(ws[1]);
        ws[1] -= over.min(ws[1] - floor);
    }
    if symbols && lead >= 2 && used(ws) > budget {
        ws[0] = 1;
    }
    for j in (0..lead.min(2)).rev() {
        let over = used(ws).saturating_sub(budget);
        if over == 0 {
            return;
        }
        let floor = 6.min(ws[j]);
        ws[j] -= over.min(ws[j] - floor);
    }
}

/// `✓ ok`, `↑ outdated`: a one-column symbol, a space, a word.
fn is_state_cell(text: &str) -> bool {
    let mut cs = text.chars();
    matches!((cs.next(), cs.next()), (Some(sym), Some(' ')) if sym.width() == Some(1) && !sym.is_alphanumeric())
}

/// A cell's text in `w` columns: cut with an ellipsis, except that a state cell (`✓ ok`) too
/// narrow for its word keeps its symbol.
fn cell_text(cell: &Span, w: usize, ascii: bool) -> String {
    let text = cell.text.as_str();
    if unicode_width::UnicodeWidthStr::width(text) > w {
        if is_state_cell(text) && w < 6 {
            return text.chars().next().map(String::from).unwrap_or_default();
        }
        if let Some(short) = &cell.short {
            return fit(short, w, ascii);
        }
    }
    fit(text, w, ascii)
}

/// The cell widths of each section: the widest cell per position, fitted into `inner`. One
/// rule holds for the whole pane: when one section has to show its states as symbols alone,
/// every section does, so groups side by side never shorten the same words differently.
fn section_widths(pane: &Pane, inner: usize) -> Vec<Vec<usize>> {
    let fitted = |force_symbols: bool| -> Vec<(Vec<usize>, bool, usize)> {
        pane.sections
            .iter()
            .map(|s| section_fit(s, inner, force_symbols))
            .collect()
    };
    let mut out = fitted(false);
    let cut = out
        .iter()
        .any(|(ws, symbols, natural)| *symbols && ws.first().is_some_and(|w| *w < *natural));
    if cut {
        out = fitted(true);
    }
    out.into_iter().map(|(ws, _, _)| ws).collect()
}

/// One section's widths, whether its first cells are all states, and their natural width.
fn section_fit(
    s: &crate::model::Section,
    inner: usize,
    force_symbols: bool,
) -> (Vec<usize>, bool, usize) {
    let n = s.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let mut ws = vec![0usize; n];
    let mut shorts = vec![0usize; n];
    // A one-cell row ("and 12 more") among wider ones takes the line, not a column.
    for row in s.rows.iter().filter(|r| r.cells.len() > 1 || n == 1) {
        for (j, c) in row.cells.iter().enumerate() {
            ws[j] = ws[j].max(c.width());
            shorts[j] = shorts[j].max(c.min_width());
        }
    }
    let wraps = s.rows.iter().any(|r| {
        r.wrap && (r.cells.last().is_some_and(|c| !c.text.is_empty()) || !r.tail.is_empty())
    });
    // Room for the last cell: trailing cells before it give way first.
    let last = s
        .rows
        .iter()
        .filter(|r| r.cells.len() == n && n > 1)
        .filter_map(|r| r.cells.last())
        .map(|c| c.width())
        .max()
        .unwrap_or(0);
    let mut reserve = if wraps {
        16.min(inner / 3)
    } else {
        last.min(24).min(inner / 3)
    };
    // A kept cell (a category) is shown whole: the last cell gets only what is left of the
    // line after the state, the name and the kept cells (at least 8 cells).
    let kept: Vec<usize> = (2..n.saturating_sub(1))
        .filter(|&j| {
            s.rows
                .iter()
                .any(|r| r.cells.get(j).is_some_and(|c| c.keep))
        })
        .collect();
    if !kept.is_empty() && n > 2 {
        let fixed: usize = [0, 1].iter().chain(kept.iter()).map(|&j| ws[j] + GAP).sum();
        // Too narrow even for that: the category gives way like any other cell.
        if inner >= fixed + 8 {
            reserve = reserve.min(inner - fixed);
        }
    }
    let symbols = n > 1
        && s.rows
            .iter()
            .filter(|r| r.cells.len() > 1)
            .all(|r| r.cells.first().is_some_and(|c| is_state_cell(&c.text)));
    let natural = ws.first().copied().unwrap_or(0);
    if symbols && force_symbols && natural > 1 {
        ws[0] = 1;
        shorts[0] = 1;
    }
    fit_cells(&mut ws, &shorts, inner, reserve, symbols);
    (ws, symbols, natural)
}

/// Where the last cell of a row starts, relative to the first cell.
fn last_cell_offset(ws: &[usize], ncells: usize) -> usize {
    ws.iter()
        .take(ncells.saturating_sub(1))
        .filter(|w| **w > 0)
        .map(|w| w + GAP)
        .sum()
}

/// The width a pane would like: its widest aligned row, title or (capped) text line.
pub fn natural_width(pane: &Pane) -> usize {
    const TEXT_CAP: usize = 60;
    let tw = |t: &str| unicode_width::UnicodeWidthStr::width(t);
    let mut w = tw(&pane.title);
    for l in &pane.headline {
        w = w.max(tw(&l.text()).min(TEXT_CAP));
    }
    for s in &pane.sections {
        let summary: usize = s.summary.iter().map(|x| x.width() + GAP).sum();
        w = w.max(tw(&s.title) + summary);
        let n = s.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        let mut ws = vec![0usize; n];
        for row in &s.rows {
            for (j, c) in row.cells.iter().enumerate() {
                ws[j] = ws[j].max(c.width());
            }
        }
        for row in &s.rows {
            let lead = last_cell_offset(&ws, row.cells.len());
            let last = row.cells.last().map_or(0, Span::width)
                + row.tail.iter().map(Span::width).sum::<usize>();
            let rw = lead + if row.wrap { last.min(TEXT_CAP) } else { last };
            w = w.max(rw);
        }
        for l in &s.lines {
            w = w.max(tw(&l.text()).min(TEXT_CAP));
        }
    }
    // The margins and the selection mark.
    w + 3
}

/// One drawn line of a column.
enum DLine {
    Text(Line),
    /// A line of an external previewer's output: drawn as it is, cut at the width.
    Raw(Line),
    Title(usize),
    /// A row; `flow` is the part of a wrapping row's last cell on this line, and only the
    /// first part (`part == 0`) draws the leading cells.
    Row {
        flat: usize,
        sec: usize,
        idx: usize,
        part: usize,
        flow: Option<Line>,
    },
    Blank,
}

fn layout_lines(
    pane: &Pane,
    width: usize,
    ws: &[Vec<usize>],
    body: Option<BodyLines>,
) -> Vec<DLine> {
    let inner = width.saturating_sub(2);
    let mut v = Vec::new();
    for l in &pane.headline {
        for w in wrap(l, inner) {
            v.push(DLine::Text(w));
        }
    }
    match body {
        Some(BodyLines::Raw(lines)) => v.extend(lines.into_iter().map(DLine::Raw)),
        Some(BodyLines::Wrapped(lines)) => {
            for l in &lines {
                for w in wrap(l, inner) {
                    v.push(DLine::Text(w));
                }
            }
        }
        None => {}
    }
    let mut flat = 0;
    for (si, s) in pane.sections.iter().enumerate() {
        if !v.is_empty() {
            v.push(DLine::Blank);
        }
        if !s.title.is_empty() {
            v.push(DLine::Title(si));
        }
        for l in &s.lines {
            for w in wrap(l, inner) {
                v.push(DLine::Text(w));
            }
        }
        for (idx, row) in s.rows.iter().enumerate() {
            if row.wrap && !row.cells.is_empty() {
                let off = last_cell_offset(&ws[si], row.cells.len());
                let mut spans = vec![row.cells[row.cells.len() - 1].clone()];
                spans.extend(row.tail.iter().cloned());
                let fw = inner.saturating_sub(off).max(4);
                for (part, l) in wrap(&Line::new(spans), fw).into_iter().enumerate() {
                    v.push(DLine::Row {
                        flat,
                        sec: si,
                        idx,
                        part,
                        flow: Some(l),
                    });
                }
            } else {
                v.push(DLine::Row {
                    flat,
                    sec: si,
                    idx,
                    part: 0,
                    flow: None,
                });
            }
            flat += 1;
        }
    }
    v
}

/// A body as the layout draws it.
pub enum BodyLines {
    /// The external previewer's output, already laid out for the width.
    Raw(Vec<Line>),
    /// The built-in rendering, wrapped by the layout.
    Wrapped(Vec<Line>),
}

/// Column widths. A views column first is narrow and fixed. The focused list gets its natural
/// width, up to half the screen; a parent list gets at most 30%; the columns after the focused
/// one share what is left (the details more than the preview), so moving the cursor does not
/// move the borders.
pub fn widths(total: u16, cols: &[Column], focus: usize, nat: &[usize]) -> Vec<u16> {
    let n = cols.len().max(1);
    let avail = total.saturating_sub((n - 1) as u16) as usize;
    if n == 1 {
        return vec![avail as u16];
    }
    let mut out = vec![0usize; n];
    let mut rest = avail;
    let mut first = 0;
    if cols[0].node == Some(Node::Views) {
        out[0] = 18.min(avail / 4);
        rest -= out[0];
        first = 1;
    }
    const FLOOR: usize = 26;
    let after = n - 1 - focus.min(n - 1);
    // The focused column and its parents.
    for (i, w) in out
        .iter_mut()
        .enumerate()
        .take(focus.min(n - 1) + 1)
        .skip(first)
    {
        let cap = if i == focus {
            avail / 2
        } else {
            avail * 3 / 10
        };
        *w = nat
            .get(i)
            .copied()
            .unwrap_or(FLOOR)
            .clamp(FLOOR.min(cap), cap.max(1));
    }
    // Leave the columns after it at least a floor each: parents give way first, then the
    // focused column.
    let focus = focus.min(n - 1);
    let lists = |out: &[usize]| out[first..=focus].iter().sum::<usize>();
    let mut over = (lists(&out) + after * FLOOR).saturating_sub(rest);
    for i in (first..focus).chain([focus]) {
        let take = over.min(out[i].saturating_sub(FLOOR.min(out[i])));
        out[i] -= take;
        over -= take;
    }
    let left = rest.saturating_sub(lists(&out));
    match after {
        0 => {
            // Nothing after the focus: it takes the rest.
            out[n - 1] += left;
        }
        1 => out[n - 1] = left,
        _ => {
            // Details then preview: 55/45 of what is left.
            let d = left * 55 / 100;
            out[focus + 1] = d;
            let between = left - d;
            let k = n - focus - 2;
            for (j, i) in (focus + 2..n).enumerate() {
                out[i] = if j + 1 == k {
                    between - between / k * (k - 1)
                } else {
                    between / k
                };
            }
        }
    }
    out.into_iter().map(|w| w as u16).collect()
}

impl App {
    pub(crate) fn style(&self, span: &Span, muted: bool) -> Style {
        let tok = if muted && span.tok != Tok::Err {
            Tok::Muted
        } else {
            span.tok
        };
        self.palette.style(tok, span.bold)
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let buf = f.buffer_mut();
        self.hits.clear();
        if area.width < 20 || area.height < 6 {
            put(
                buf,
                0,
                0,
                area.width as usize,
                "Make the terminal larger",
                Style::default(),
            );
            return;
        }
        let ncols = column_count(area.width);
        let (start, cols) = self.window(ncols);
        self.ensure_loaded(start, &cols);
        self.hits.start = start;
        self.drawn = cols
            .iter()
            .map(|c| (c.key.clone(), c.node.clone()))
            .collect();

        self.draw_header(buf, Rect::new(0, 0, area.width, 1), ncols == 1);
        let body = Rect::new(0, 1, area.width, area.height - 3);
        self.body_height = body.height.saturating_sub(2) as usize;
        let top = self.top();
        let nat: Vec<usize> = cols.iter().map(|c| natural_width(&c.pane)).collect();
        let ws = widths(body.width, &cols, top - start, &nat);
        let mut x = 0;
        for (i, (c, w)) in cols.iter().zip(ws).enumerate() {
            if i > 0 {
                for y in body.y..body.y + body.height {
                    put(buf, x, y, 1, "│", self.palette.style(Tok::Muted, false));
                }
                x += 1;
            }
            let r = Rect::new(x, body.y, w, body.height);
            self.draw_column(buf, r, c, start + i, start + i == top);
            x += w;
        }
        let focused = &cols[top - start];
        self.draw_status(
            buf,
            Rect::new(0, area.height - 2, area.width, 1),
            &focused.pane,
        );
        self.draw_footer(
            buf,
            Rect::new(0, area.height - 1, area.width, 1),
            &focused.pane,
        );
        self.draw_overlay(buf, area);
    }

    fn draw_header(&self, buf: &mut Buffer, r: Rect, crumbs_only: bool) {
        let mut x = put(
            buf,
            r.x,
            r.y,
            r.width as usize,
            " dots ",
            self.palette.badge(),
        );
        x += 1;
        let crumbs: Vec<String> = self.stack.iter().skip(1).map(Node::crumb).collect();
        let sep = if self.ascii { " > " } else { " › " };
        for (i, c) in crumbs.iter().enumerate() {
            let left = (r.width.saturating_sub(x)) as usize;
            if i > 0 {
                x = put(
                    buf,
                    x,
                    r.y,
                    left,
                    sep,
                    self.palette.style(Tok::Muted, false),
                );
            }
            let left = (r.width.saturating_sub(x)) as usize;
            let last = i + 1 == crumbs.len();
            let st = self
                .palette
                .style(if last { Tok::Text } else { Tok::Muted }, last);
            x = put(buf, x, r.y, left, &fit(c, left, self.ascii), st);
        }
        if crumbs_only {
            return;
        }
        // The repo and machine, on the right, when there is room.
        let cx = self.ctx();
        if let crate::panels::Data::Ready(d, _) = cx.data(&crate::panels::status_all())
            && let Some(h) = d.get("header")
        {
            // As much of it as fits: tags, then OS, machine and commit give way.
            for level in 0..=4 {
                let line = crate::panels::home_context(h, level);
                let w = unicode_width::UnicodeWidthStr::width(line.text().as_str()) as u16;
                if x + 4 + w < r.width {
                    let mut cx2 = r.width - w - 1;
                    for s in &line.spans {
                        cx2 = put(buf, cx2, r.y, s.width(), &s.text, self.style(s, false));
                    }
                    break;
                }
            }
        }
    }

    fn draw_column(
        &mut self,
        buf: &mut Buffer,
        r: Rect,
        col: &Column,
        chain: usize,
        focused: bool,
    ) {
        self.hits.add_column(r, chain);
        let w = r.width as usize;
        // Title row.
        let title_style = self
            .palette
            .style(if focused { Tok::Text } else { Tok::Muted }, true);
        put(
            buf,
            r.x + 1,
            r.y,
            w.saturating_sub(3),
            &fit(&col.pane.title, w.saturating_sub(3), self.ascii),
            title_style,
        );
        if col.pane.load == Load::Loading || col.pane.stale {
            put(
                buf,
                r.x + r.width - 2,
                r.y,
                1,
                ellipsis(self.ascii)
                    .chars()
                    .next()
                    .map(String::from)
                    .unwrap_or_default()
                    .as_str(),
                self.palette.style(Tok::Muted, false),
            );
        }
        let height = r.height.saturating_sub(2) as usize;
        let y0 = r.y + 2;
        let inner = w.saturating_sub(2);
        // Cell widths per section (all cells but the last are aligned).
        let sec_widths = section_widths(&col.pane, inner);
        let body = col.pane.body.as_ref().map(|b| self.body_lines(b, inner));
        let lines = layout_lines(&col.pane, w, &sec_widths, body);
        let cursor = self.cursor_of(&col.key, &col.pane);
        let has_rows = col.pane.row_count() > 0;
        let cursor_line = lines
            .iter()
            .position(|l| matches!(l, DLine::Row { flat, part: 0, .. } if *flat == cursor));
        let cursor_end = lines
            .iter()
            .rposition(|l| matches!(l, DLine::Row { flat, .. } if *flat == cursor));
        let st = self.states.entry(col.key.clone()).or_default();
        let max_scroll = lines.len().saturating_sub(height);
        if focused && let (Some(cl), Some(ce)) = (cursor_line, cursor_end) {
            if cursor == 0 {
                st.scroll = 0;
            }
            if ce >= st.scroll + height {
                st.scroll = ce + 1 - height;
            }
            if cl < st.scroll {
                st.scroll = cl;
            }
        }
        st.scroll = st.scroll.min(max_scroll);
        let scroll = st.scroll;

        let muted_pane = col.pane.stale;
        let end = r.x + r.width - 1;
        for (i, dl) in lines.iter().skip(scroll).take(height).enumerate() {
            let y = y0 + i as u16;
            let x0 = r.x + 1;
            match dl {
                DLine::Blank => {}
                DLine::Text(l) | DLine::Raw(l) => {
                    let mut x = x0;
                    for s in &l.spans {
                        let left = end.saturating_sub(x) as usize;
                        x = put(buf, x, y, left, &s.text, self.style(s, muted_pane));
                    }
                }
                DLine::Title(si) => {
                    let s = &col.pane.sections[*si];
                    let mut x = put(
                        buf,
                        x0,
                        y,
                        inner,
                        &fit(&s.title, inner, self.ascii),
                        self.palette.style(Tok::Text, true),
                    );
                    for sp in &s.summary {
                        let left = (r.x + r.width).saturating_sub(x + 3) as usize;
                        x = put(buf, x + 2, y, left, &sp.text, self.style(sp, false));
                    }
                }
                DLine::Row {
                    flat,
                    sec,
                    idx,
                    part,
                    flow,
                } => {
                    let row = &col.pane.sections[*sec].rows[*idx];
                    let selected = has_rows && *flat == cursor;
                    let line_rect = Rect::new(r.x, y, r.width, 1);
                    let base = if selected && focused {
                        self.palette.focus()
                    } else if selected {
                        self.palette.selected()
                    } else {
                        Style::default()
                    };
                    buf.set_style(line_rect, base);
                    if selected && *part == 0 {
                        let g = if self.ascii { ">" } else { "›" };
                        put(
                            buf,
                            r.x,
                            y,
                            1,
                            g,
                            base.patch(self.palette.style(Tok::Accent, true)),
                        );
                    }
                    let ws = &sec_widths[*sec];
                    let dim = row.dim || muted_pane;
                    if let Some(flow) = flow {
                        // A wrapping row: the leading cells on the first line, then its part
                        // of the last cell.
                        let n = row.cells.len();
                        let mut x = x0;
                        if *part == 0 {
                            for (j, c) in row.cells.iter().enumerate().take(n.saturating_sub(1)) {
                                let cw = ws[j];
                                if cw == 0 || x >= end {
                                    continue;
                                }
                                let cw = cw.min((end - x) as usize);
                                let style = base.patch(self.style(c, dim));
                                put(buf, x, y, cw, &cell_text(c, cw, self.ascii), style);
                                x += (cw + GAP) as u16;
                            }
                        } else {
                            x = x0 + last_cell_offset(ws, n) as u16;
                        }
                        for s in &flow.spans {
                            let left = end.saturating_sub(x) as usize;
                            x = put(buf, x, y, left, &s.text, base.patch(self.style(s, dim)));
                        }
                    } else {
                        let mut x = x0;
                        let n = row.cells.len();
                        for (j, c) in row.cells.iter().enumerate() {
                            if x >= end {
                                break;
                            }
                            let left = (end - x) as usize;
                            // The last cell with text takes the rest of the line.
                            let last = row.cells[j + 1..].iter().all(|c| c.text.is_empty());
                            let cw = if last { left } else { ws[j].min(left) };
                            if cw == 0 {
                                continue;
                            }
                            // A last cell squeezed to a stub says nothing: leave it out.
                            if last && cw < 6 && c.width() > cw {
                                break;
                            }
                            let text = cell_text(c, cw, self.ascii);
                            let style = base.patch(self.style(c, dim));
                            put(buf, x, y, cw, &text, style);
                            x += cw as u16;
                            if j + 1 < n {
                                x += GAP as u16;
                            }
                        }
                    }
                    self.hits.add(
                        line_rect,
                        Hit::Row {
                            col: chain,
                            row: *flat,
                        },
                    );
                }
            }
        }
    }

    fn draw_status(&mut self, buf: &mut Buffer, r: Rect, pane: &Pane) {
        let muted = self.palette.style(Tok::Muted, false);
        // Right: the data age (clickable: refresh).
        let age = if pane.load == Load::Loading {
            "loading…".to_string()
        } else if let Some(t) = pane.checked {
            let a = crate::util::ago(t, self.now());
            let a = if a == "just now" {
                "checked just now".into()
            } else {
                format!("checked {a}")
            };
            if pane.stale {
                format!("{a} · refreshing")
            } else {
                a
            }
        } else {
            String::new()
        };
        let aw = unicode_width::UnicodeWidthStr::width(age.as_str()) as u16;
        let right_x = r.width.saturating_sub(aw + 1);
        if !age.is_empty() {
            put(buf, right_x, r.y, aw as usize, &age, muted);
            self.hits.add(Rect::new(right_x, r.y, aw, 1), Hit::Age);
        }
        let left_w = right_x.saturating_sub(2) as usize;
        let cursor = if self.ascii { "_" } else { "▏" };
        let line = match &self.mode {
            Mode::Filter { input } => Line::new(vec![
                Span::hint("/"),
                Span::plain(format!("{input}{cursor}")),
            ]),
            Mode::Command { input } => Line::new(vec![
                Span::hint(":"),
                Span::plain(format!("{input}{cursor}")),
            ]),
            _ => match &self.status {
                Some(s) => s.line.clone(),
                None => {
                    let key = self.focused_node().key();
                    match self.filters.get(&key).filter(|f| !f.is_empty()) {
                        Some(f) => Line::new(vec![Span::muted("filter: "), Span::plain(f.clone())]),
                        None if self.busy() => Line::muted("Loading in the background…"),
                        None => Line::default(),
                    }
                }
            },
        };
        let mut x = r.x + 1;
        for s in &line.spans {
            let left = (left_w as u16).saturating_sub(x) as usize;
            x = put(
                buf,
                x,
                r.y,
                left,
                &fit(&s.text, left, self.ascii),
                self.style(s, false),
            );
        }
    }

    fn draw_footer(&mut self, buf: &mut Buffer, r: Rect, _pane: &Pane) {
        let hints: Vec<(Option<Action>, String, String)> = match &self.mode {
            Mode::Filter { .. } => vec![
                (None, "Enter".into(), "keep".into()),
                (None, "Esc".into(), "clear".into()),
            ],
            Mode::Command { .. } => vec![
                (None, "Enter".into(), "run".into()),
                (None, "Esc".into(), "cancel".into()),
            ],
            Mode::Menu { .. } => vec![
                (None, "j/k".into(), "move".into()),
                (None, "Enter".into(), "run".into()),
                (None, "Esc".into(), "close".into()),
            ],
            Mode::Confirm { .. } => vec![
                (None, "y".into(), "yes".into()),
                (None, "n".into(), "no".into()),
                (None, "Enter".into(), "keeps the highlighted answer".into()),
            ],
            Mode::Plan { .. } => vec![
                (None, "y".into(), "run it".into()),
                (None, "n".into(), "cancel".into()),
                (None, "j/k".into(), "scroll".into()),
                (None, "Enter".into(), "keeps the highlighted answer".into()),
            ],
            Mode::Help { .. } => vec![(None, "Esc".into(), "close".into())],
            Mode::Normal => self.normal_hints(),
        };
        let mut x = r.x + 1;
        for (a, k, label) in hints {
            let need = (k.chars().count() + label.chars().count() + 3) as u16;
            if x + need > r.width {
                break;
            }
            let x0 = x;
            x = put(
                buf,
                x,
                r.y,
                k.len() + 4,
                &k,
                self.palette.style(Tok::Hint, true),
            );
            x = put(
                buf,
                x + 1,
                r.y,
                label.len() + 1,
                &label,
                self.palette.style(Tok::Muted, false),
            );
            if let Some(a) = a {
                self.hits.add(Rect::new(x0, r.y, x - x0, 1), Hit::Footer(a));
            }
            x += 2;
        }
    }

    fn normal_hints(&mut self) -> Vec<(Option<Action>, String, String)> {
        // What the highlighted row offers, with its current keys (a rebinding shows here).
        let bound: Vec<(Action, String)> = self
            .available_actions()
            .iter()
            .filter_map(|a| a.action.map(|x| (x, a.label.to_lowercase())))
            .collect();
        let km = &self.keymap;
        let mut v = vec![(
            Some(Action::MoveDown),
            format!(
                "{}/{}",
                km.label(Action::MoveDown),
                km.label(Action::MoveUp)
            ),
            "move".to_string(),
        )];
        let mut push = |a: Action, label: &str| {
            let k = km.label(a);
            if !k.is_empty() && !v.iter().any(|(x, _, _)| *x == Some(a)) {
                v.push((Some(a), k, label.to_string()));
            }
        };
        push(Action::Open, "open");
        push(Action::Back, "back");
        push(Action::Help, "help");
        for (a, label) in &bound {
            push(*a, label);
        }
        push(Action::Menu, "actions");
        push(Action::Filter, "filter");
        push(Action::Command, "command");
        push(Action::Refresh, "refresh");
        push(Action::NextSection, "section");
        push(Action::Quit, "quit");
        v
    }

    fn overlay_box(&self, buf: &mut Buffer, area: Rect, w: u16, h: u16, title: &str) -> Rect {
        let w = w.min(area.width.saturating_sub(2)).max(10);
        let h = h.min(area.height.saturating_sub(2)).max(3);
        let r = Rect::new(
            area.x + (area.width - w) / 2,
            area.y + (area.height - h) / 2,
            w,
            h,
        );
        let st = self.palette.overlay();
        buf.set_style(r, st);
        for y in r.y..r.y + r.height {
            for x in r.x..r.x + r.width {
                if let Some(c) = buf.cell_mut((x, y)) {
                    c.set_symbol(" ");
                }
            }
        }
        let (h_, v_, tl, tr, bl, br) = if self.ascii {
            ("-", "|", "+", "+", "+", "+")
        } else {
            ("─", "│", "╭", "╮", "╰", "╯")
        };
        let bs = st.patch(self.palette.style(Tok::Muted, false));
        for x in r.x + 1..r.x + r.width - 1 {
            put(buf, x, r.y, 1, h_, bs);
            put(buf, x, r.y + r.height - 1, 1, h_, bs);
        }
        for y in r.y + 1..r.y + r.height - 1 {
            put(buf, r.x, y, 1, v_, bs);
            put(buf, r.x + r.width - 1, y, 1, v_, bs);
        }
        put(buf, r.x, r.y, 1, tl, bs);
        put(buf, r.x + r.width - 1, r.y, 1, tr, bs);
        put(buf, r.x, r.y + r.height - 1, 1, bl, bs);
        put(buf, r.x + r.width - 1, r.y + r.height - 1, 1, br, bs);
        let t = format!(
            " {} ",
            fit(title, (w as usize).saturating_sub(6), self.ascii)
        );
        put(
            buf,
            r.x + 2,
            r.y,
            t.chars().count(),
            &t,
            st.patch(self.palette.style(Tok::Text, true)),
        );
        Rect::new(
            r.x + 2,
            r.y + 1,
            r.width.saturating_sub(4),
            r.height.saturating_sub(2),
        )
    }

    fn draw_overlay(&mut self, buf: &mut Buffer, area: Rect) {
        let st = self.palette.overlay();
        match self.mode.clone() {
            Mode::Menu {
                title,
                items,
                cursor,
            } => {
                let lw = items
                    .iter()
                    .map(|a| a.label.chars().count())
                    .max()
                    .unwrap_or(0);
                let cw = items
                    .iter()
                    .map(|a| a.command_line().chars().count())
                    .max()
                    .unwrap_or(0);
                let w = (lw + cw + 10).max(title.chars().count() + 8) as u16;
                let inner = self.overlay_box(buf, area, w, items.len() as u16 + 4, &title);
                for (i, a) in items.iter().enumerate() {
                    let y = inner.y + 1 + i as u16;
                    if y >= inner.y + inner.height {
                        break;
                    }
                    let line = Rect::new(inner.x, y, inner.width, 1);
                    let base = if i == cursor {
                        self.palette.focus()
                    } else {
                        st
                    };
                    buf.set_style(line, base);
                    let label = if a.confirm {
                        format!("{}{}", a.label, ellipsis(self.ascii))
                    } else {
                        a.label.clone()
                    };
                    put(
                        buf,
                        inner.x,
                        y,
                        lw + 1,
                        &label,
                        base.patch(self.palette.style(Tok::Text, i == cursor)),
                    );
                    let left = (inner.width as usize).saturating_sub(lw + 3);
                    put(
                        buf,
                        inner.x + lw as u16 + 3,
                        y,
                        left,
                        &fit(&a.command_line(), left, self.ascii),
                        base.patch(self.palette.style(Tok::Muted, false)),
                    );
                    self.hits.add(line, Hit::MenuItem(i));
                }
            }
            Mode::Confirm { action, yes } => {
                let q = format!("{}?", action.label);
                let cmd = format!("This runs `{}`.", action.command_line());
                let w = (cmd.chars().count().max(q.chars().count()) + 8).max(30) as u16;
                let inner = self.overlay_box(buf, area, w, 7, "Confirm");
                put(
                    buf,
                    inner.x,
                    inner.y,
                    inner.width as usize,
                    &q,
                    st.patch(self.palette.style(Tok::Text, true)),
                );
                put(
                    buf,
                    inner.x,
                    inner.y + 1,
                    inner.width as usize,
                    &fit(&cmd, inner.width as usize, self.ascii),
                    st.patch(self.palette.style(Tok::Muted, false)),
                );
                let y = inner.y + 3;
                let mut x = inner.x;
                for (label, val) in [("[ No ]", false), ("[ Yes ]", true)] {
                    let s = if val == yes {
                        self.palette.focus()
                    } else {
                        st.patch(self.palette.style(Tok::Text, false))
                    };
                    let nx = put(buf, x, y, label.len(), label, s);
                    self.hits.add(Rect::new(x, y, nx - x, 1), Hit::Confirm(val));
                    x = nx + 2;
                }
            }
            Mode::Plan {
                action,
                queries,
                yes,
                scroll,
            } => {
                let (title, lines) = self.plan_lines(&action, &queries);
                let w = area.width.saturating_sub(6).min(110);
                let h = area.height.saturating_sub(4);
                let inner = self.overlay_box(buf, area, w, h, &title);
                // The plan, scrolled; the question and the buttons stay at the bottom.
                let body_h = inner.height.saturating_sub(3) as usize;
                let wrapped: Vec<Line> = lines
                    .iter()
                    .flat_map(|l| wrap(l, inner.width as usize))
                    .collect();
                let max = wrapped.len().saturating_sub(body_h);
                let scroll = scroll.min(max);
                if let Mode::Plan { scroll: s, .. } = &mut self.mode {
                    *s = scroll;
                }
                for (i, l) in wrapped.iter().skip(scroll).take(body_h).enumerate() {
                    let mut x = inner.x;
                    let y = inner.y + i as u16;
                    for sp in &l.spans {
                        let left = (inner.x + inner.width).saturating_sub(x) as usize;
                        x = put(buf, x, y, left, &sp.text, st.patch(self.style(sp, false)));
                    }
                }
                if max > 0 {
                    let more = format!(
                        "{} of {} lines",
                        (scroll + body_h).min(wrapped.len()),
                        wrapped.len()
                    );
                    let mw = more.chars().count() as u16;
                    put(
                        buf,
                        inner.x + inner.width.saturating_sub(mw),
                        inner.y + body_h as u16,
                        mw as usize,
                        &more,
                        st.patch(self.palette.style(Tok::Muted, false)),
                    );
                }
                let y = inner.y + inner.height - 1;
                let q = format!("{}? ", action.label);
                let mut x = put(
                    buf,
                    inner.x,
                    y,
                    inner.width as usize,
                    &q,
                    st.patch(self.palette.style(Tok::Text, true)),
                );
                for (label, val) in [("[ No ]", false), ("[ Yes ]", true)] {
                    let s = if val == yes {
                        self.palette.focus()
                    } else {
                        st.patch(self.palette.style(Tok::Text, false))
                    };
                    let nx = put(buf, x, y, label.len(), label, s);
                    self.hits.add(Rect::new(x, y, nx - x, 1), Hit::Confirm(val));
                    x = nx + 2;
                }
                let cmd = format!("runs `{}` in the terminal", action.command_line());
                let left = (inner.x + inner.width).saturating_sub(x) as usize;
                put(
                    buf,
                    x,
                    y,
                    left,
                    &fit(&cmd, left, self.ascii),
                    st.patch(self.palette.style(Tok::Muted, false)),
                );
            }
            Mode::Help { scroll } => {
                let lines = self.help_lines();
                let w = 100u16;
                let h = area.height.saturating_sub(4);
                let inner = self.overlay_box(buf, area, w, h, "Keys");
                let max = lines.len().saturating_sub(inner.height as usize);
                let scroll = scroll.min(max);
                if let Mode::Help { scroll: s } = &mut self.mode {
                    *s = scroll;
                }
                for (i, l) in lines
                    .iter()
                    .skip(scroll)
                    .take(inner.height as usize)
                    .enumerate()
                {
                    let mut x = inner.x;
                    let y = inner.y + i as u16;
                    for sp in &l.spans {
                        let left = (inner.x + inner.width).saturating_sub(x) as usize;
                        x = put(
                            buf,
                            x,
                            y,
                            left,
                            &fit(&sp.text, left, self.ascii),
                            st.patch(self.style(sp, false)),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn help_lines(&self) -> Vec<Line> {
        let mut v = Vec::new();
        let kw = 22usize;
        for a in Action::ALL.iter() {
            let keys = self.keymap.labels(*a);
            let keys = if keys.is_empty() {
                "(unbound)".to_string()
            } else {
                keys
            };
            v.push(Line::new(vec![
                Span::hint(format!("{keys:<kw$}")),
                Span::muted(format!("{:<16}", a.name())),
                Span::plain(a.describe()),
            ]));
        }
        v.push(Line::blank());
        v.push(Line::plain(
            "Mouse: click selects, double-click opens, the wheel scrolls the column",
        ));
        v.push(Line::plain(
            "under the pointer, right-click shows the actions.",
        ));
        v.push(Line::muted(
            "To select text while the mouse is captured, hold Shift (Option on iTerm2) while dragging.",
        ));
        v.push(Line::muted(
            "Change keys in ui.toml under [keys], e.g. tick = \"x\".",
        ));
        if !self.keymap.errors.is_empty() {
            v.push(Line::blank());
            v.push(Line::new(vec![Span::new("Problems in [keys]:", Tok::Warn)]));
            for e in &self.keymap.errors {
                v.push(Line::plain(format!("  {e}")));
            }
        }
        v
    }
}
