use std::cell::Cell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{self as gtk, glib};

use crate::data::models::{LineKind, ParsedLine};
use crate::ui::chord_diagrams;

/// The main tab/chord content renderer using GtkTextView.
/// Columns are implemented by splitting content across multiple TextViews
/// arranged horizontally, since GTK4 CSS does not support column-count.
#[derive(Clone)]
pub struct TabView {
    pub scrolled_window: gtk::ScrolledWindow,
    columns_box: gtk::Box,
    text_views: Rc<std::cell::RefCell<Vec<gtk::TextView>>>,
    buffers: Rc<std::cell::RefCell<Vec<gtk::TextBuffer>>>,
    lines_cache: Rc<std::cell::RefCell<Vec<ParsedLine>>>,
    font_family: Rc<std::cell::RefCell<String>>,
    font_size: Rc<Cell<i32>>,
    chord_color: Rc<std::cell::RefCell<String>>,
    section_color: Rc<std::cell::RefCell<String>>,
    column_count: Rc<Cell<i32>>,
    transpose_steps: Rc<Cell<i32>>,
    scroll_speed_ms: Rc<Cell<u32>>,
    scroll_source_id: Rc<std::cell::RefCell<Option<glib::SourceId>>>,
    inhibit_cookie: Rc<Cell<Option<u32>>>,
    editing: Rc<Cell<bool>>,
    css_provider: gtk::CssProvider,
}

impl TabView {
    pub fn new() -> Self {
        let columns_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        columns_box.set_hexpand(true);

        // Start with a single text view
        let transpose_steps = Rc::new(Cell::new(0));
        let buffer = gtk::TextBuffer::new(None);
        Self::create_tags(&buffer, "#3584e4", "#e66100");
        let text_view = Self::make_text_view(&buffer, transpose_steps.clone());

        columns_box.append(&text_view);

        let scrolled_window = gtk::ScrolledWindow::new();
        scrolled_window.set_vexpand(true);
        scrolled_window.set_hexpand(true);
        scrolled_window.set_child(Some(&columns_box));

        let css_provider = gtk::CssProvider::new();

        let tv = TabView {
            scrolled_window,
            columns_box,
            text_views: Rc::new(std::cell::RefCell::new(vec![text_view])),
            buffers: Rc::new(std::cell::RefCell::new(vec![buffer])),
            lines_cache: Rc::new(std::cell::RefCell::new(Vec::new())),
            font_family: Rc::new(std::cell::RefCell::new("Monospace".to_string())),
            font_size: Rc::new(Cell::new(14)),
            chord_color: Rc::new(std::cell::RefCell::new("#3584e4".to_string())),
            section_color: Rc::new(std::cell::RefCell::new("#e66100".to_string())),
            transpose_steps,
            column_count: Rc::new(Cell::new(1)),
            scroll_speed_ms: Rc::new(Cell::new(500)),
            scroll_source_id: Rc::new(std::cell::RefCell::new(None)),
            inhibit_cookie: Rc::new(Cell::new(None)),
            editing: Rc::new(Cell::new(false)),
            css_provider,
        };

        tv.apply_font();
        tv
    }

    fn make_text_view(buffer: &gtk::TextBuffer, transpose: Rc<Cell<i32>>) -> gtk::TextView {
        let text_view = gtk::TextView::with_buffer(buffer);
        text_view.set_editable(false);
        text_view.set_cursor_visible(false);
        text_view.set_wrap_mode(gtk::WrapMode::None);
        text_view.set_monospace(true);
        text_view.set_left_margin(16);
        text_view.set_right_margin(16);
        text_view.set_top_margin(12);
        text_view.set_bottom_margin(12);
        text_view.set_hexpand(true);
        text_view.set_vexpand(true);
        text_view.set_extra_menu(Some(&gtk::gio::Menu::new()));

        // Chord diagram tooltip on hover
        text_view.set_has_tooltip(true);
        let buf = buffer.clone();
        text_view.connect_query_tooltip(move |tv, x, y, _keyboard, tooltip| {
            let (bx, by) = tv.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
            if let Some(iter) = tv.iter_at_location(bx, by) {
                let tag_table = buf.tag_table();
                if let Some(chord_tag) = tag_table.lookup("chord") {
                    if iter.has_tag(&chord_tag) {
                        if let Some(name) = Self::extract_chord_at_iter(&iter, &chord_tag) {
                            // Apply current transposition to the chord name
                            let steps = transpose.get();
                            let display_name = if steps != 0 {
                                chord_diagrams::transpose_chord_name(&name, steps)
                            } else {
                                name
                            };
                            if let Some(widget) =
                                chord_diagrams::chord_tooltip_widget(&display_name)
                            {
                                tooltip.set_custom(Some(&widget));
                                return true;
                            }
                        }
                    }
                }
            }
            false
        });

        text_view
    }

    /// Extract the chord name text at the given iter position from a "chord"-tagged region.
    fn extract_chord_at_iter(iter: &gtk::TextIter, tag: &gtk::TextTag) -> Option<String> {
        let mut start = *iter;
        if !start.starts_tag(Some(tag)) {
            start.backward_to_tag_toggle(Some(tag));
        }
        let mut end = *iter;
        if !end.ends_tag(Some(tag)) {
            end.forward_to_tag_toggle(Some(tag));
        }
        let text = start.text(&end);
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    fn create_tags(buffer: &gtk::TextBuffer, chord_color: &str, section_color: &str) {
        let tag_table = buffer.tag_table();

        let chord_tag = gtk::TextTag::new(Some("chord"));
        chord_tag.set_weight(700);
        chord_tag.set_foreground(Some(chord_color));
        tag_table.add(&chord_tag);

        let section_tag = gtk::TextTag::new(Some("section"));
        section_tag.set_weight(700);
        section_tag.set_foreground(Some(section_color));
        section_tag.set_pixels_above_lines(8);
        tag_table.add(&section_tag);
    }

    /// Render parsed lines, splitting across columns if needed.
    pub fn render_lines(&self, lines: &[ParsedLine]) {
        *self.lines_cache.borrow_mut() = lines.to_vec();
        self.rebuild_columns();
    }

    /// Detect whether the lyrics are predominantly RTL (Hebrew, Arabic, etc.).
    fn detect_direction(lines: &[ParsedLine]) -> gtk::TextDirection {
        let mut rtl_chars: usize = 0;
        let mut ltr_chars: usize = 0;

        for line in lines {
            if line.kind != LineKind::LyricLine {
                continue;
            }
            for ch in line.content.chars() {
                if ch.is_alphabetic() {
                    // Unicode RTL ranges: Hebrew (0590-05FF), Arabic (0600-06FF, 0750-077F),
                    // and other RTL scripts
                    let cp = ch as u32;
                    if (0x0590..=0x05FF).contains(&cp)     // Hebrew
                        || (0x0600..=0x06FF).contains(&cp)  // Arabic
                        || (0x0750..=0x077F).contains(&cp)  // Arabic Supplement
                        || (0xFB50..=0xFDFF).contains(&cp)  // Arabic Presentation Forms-A
                        || (0xFE70..=0xFEFF).contains(&cp)
                    // Arabic Presentation Forms-B
                    {
                        rtl_chars += 1;
                    } else {
                        ltr_chars += 1;
                    }
                }
            }
        }

        if rtl_chars > ltr_chars {
            gtk::TextDirection::Rtl
        } else {
            gtk::TextDirection::Ltr
        }
    }

    fn rebuild_columns(&self) {
        let cols = if self.editing.get() {
            1
        } else {
            self.column_count.get().max(1) as usize
        };
        let lines = self.lines_cache.borrow();

        // Detect text direction from lyrics
        let direction = Self::detect_direction(&lines);

        // Remove all existing text views from columns_box
        while let Some(child) = self.columns_box.first_child() {
            self.columns_box.remove(&child);
        }

        // Split lines into N roughly equal chunks
        let chunks = Self::split_lines(&lines, cols);

        let mut new_views = Vec::new();
        let mut new_buffers = Vec::new();

        let cc = self.chord_color.borrow().clone();
        let sc = self.section_color.borrow().clone();

        for (i, chunk) in chunks.iter().enumerate() {
            let buffer = gtk::TextBuffer::new(None);
            Self::create_tags(&buffer, &cc, &sc);
            let text_view = Self::make_text_view(&buffer, self.transpose_steps.clone());
            text_view.set_direction(direction);
            let editable = self.editing.get();
            text_view.set_editable(editable);
            text_view.set_cursor_visible(editable);

            Self::render_lines_into_buffer(&buffer, chunk, direction);

            // Add a separator between columns
            if i > 0 {
                let sep = gtk::Separator::new(gtk::Orientation::Vertical);
                self.columns_box.append(&sep);
            }
            self.columns_box.append(&text_view);

            new_views.push(text_view);
            new_buffers.push(buffer);
        }

        *self.text_views.borrow_mut() = new_views;
        *self.buffers.borrow_mut() = new_buffers;

        // Re-apply font to all new text views
        self.apply_font();
    }

    fn split_lines(lines: &[ParsedLine], cols: usize) -> Vec<Vec<ParsedLine>> {
        if cols <= 1 || lines.is_empty() {
            return vec![lines.to_vec()];
        }

        let total = lines.len();
        let chunk_size = (total + cols - 1) / cols;
        lines.chunks(chunk_size).map(|c| c.to_vec()).collect()
    }

    fn render_lines_into_buffer(
        buffer: &gtk::TextBuffer,
        lines: &[ParsedLine],
        direction: gtk::TextDirection,
    ) {
        buffer.set_text("");
        let mut iter = buffer.start_iter();
        // Right-to-Left Mark: forces Pango to treat the paragraph as RTL
        let rtl = direction == gtk::TextDirection::Rtl;

        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                buffer.insert(&mut iter, "\n");
            }

            // Prepend RLM to every non-empty line so chord lines (pure ASCII)
            // also get RTL base direction and align with the Hebrew lyrics
            if rtl && line.kind != LineKind::Empty {
                buffer.insert(&mut iter, "\u{200F}");
            }

            match line.kind {
                LineKind::Empty => {}
                LineKind::SectionHeader => {
                    let start_offset = iter.offset();
                    buffer.insert(&mut iter, &line.content);
                    let start = buffer.iter_at_offset(start_offset);
                    buffer.apply_tag_by_name("section", &start, &iter);
                }
                LineKind::ChordLine | LineKind::LyricLine => {
                    if line.chords.is_empty() {
                        buffer.insert(&mut iter, &line.content);
                    } else {
                        Self::render_chord_line_static(buffer, &mut iter, line);
                    }
                }
            }
        }
    }

    fn render_chord_line_static(
        buffer: &gtk::TextBuffer,
        iter: &mut gtk::TextIter,
        line: &ParsedLine,
    ) {
        let content = &line.content;
        let mut last_end = 0;

        for chord in &line.chords {
            if chord.column > last_end && chord.column <= content.len() {
                buffer.insert(iter, &content[last_end..chord.column]);
            }

            let chord_text = chord.display();
            let start_offset = iter.offset();
            buffer.insert(iter, &chord_text);
            let start = buffer.iter_at_offset(start_offset);
            buffer.apply_tag_by_name("chord", &start, iter);

            last_end = chord.column + chord_text.len();
        }

        if last_end < content.len() {
            buffer.insert(iter, &content[last_end..]);
        }
    }

    pub fn set_font_size(&self, size: i32) {
        self.font_size.set(size.clamp(8, 32));
        self.apply_font();
    }

    pub fn get_font_size(&self) -> i32 {
        self.font_size.get()
    }

    pub fn set_transpose_steps(&self, steps: i32) {
        self.transpose_steps.set(steps);
    }

    pub fn set_font_family(&self, family: &str) {
        *self.font_family.borrow_mut() = family.to_string();
        self.apply_font();
    }

    fn apply_font(&self) {
        let family = self.font_family.borrow().clone();
        let size = self.font_size.get();

        let css = format!(
            "textview {{ font-family: \"{}\"; font-size: {}pt; }}",
            family, size
        );

        self.css_provider.load_from_data(&css);

        // Apply to all text views
        for tv in self.text_views.borrow().iter() {
            gtk::style_context_add_provider_for_display(
                &tv.display(),
                &self.css_provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
    }

    pub fn set_chord_color(&self, color: &str) {
        *self.chord_color.borrow_mut() = color.to_string();
        self.rebuild_columns(); // re-render with new color
    }

    pub fn set_section_color(&self, color: &str) {
        *self.section_color.borrow_mut() = color.to_string();
        self.rebuild_columns();
    }

    // --- Edit mode ---
    pub fn set_editable(&self, editable: bool) {
        self.editing.set(editable);
        if editable && self.text_views.borrow().len() > 1 {
            // Collapse multi-column view into a single editable TextView
            self.rebuild_columns();
        }
        for tv in self.text_views.borrow().iter() {
            tv.set_editable(editable);
            tv.set_cursor_visible(editable);
        }
        if editable {
            if let Some(tv) = self.text_views.borrow().first() {
                tv.grab_focus();
            }
        }
    }

    pub fn get_text(&self) -> String {
        let buffers = self.buffers.borrow();
        let parts: Vec<String> = buffers
            .iter()
            .map(|buf| {
                let text = buf.text(&buf.start_iter(), &buf.end_iter(), true);
                text.replace('\u{200F}', "")
            })
            .collect();
        parts.join("\n")
    }

    // --- Column support ---
    pub fn set_columns(&self, cols: i32) {
        let clamped = cols.clamp(1, 4);
        if clamped != self.column_count.get() {
            self.column_count.set(clamped);
            self.rebuild_columns();
        }
    }

    // --- Auto-scroll ---
    pub fn start_autoscroll(&self, window: &gtk4::Window) {
        self.stop_autoscroll(window);

        // Don't start if there's nothing to scroll
        let vadj = self.scrolled_window.vadjustment();
        if vadj.upper() <= vadj.page_size() {
            return;
        }

        // Inhibit idle/screensaver while scrolling
        if let Some(app) = window.application() {
            let cookie = app.inhibit(
                Some(window),
                gtk::ApplicationInhibitFlags::IDLE,
                Some("Auto-scroll is active"),
            );
            self.inhibit_cookie.set(Some(cookie));
        }

        let scrolled = self.scrolled_window.clone();
        let speed = self.scroll_speed_ms.get();
        let source_id_ref = self.scroll_source_id.clone();

        let source_id =
            glib::timeout_add_local(std::time::Duration::from_millis(speed as u64), move || {
                let vadj = scrolled.vadjustment();
                let current = vadj.value();
                let upper = vadj.upper() - vadj.page_size();
                if current < upper {
                    vadj.set_value(current + 1.0);
                    glib::ControlFlow::Continue
                } else {
                    // Timer ended naturally — clear stored ID so stop_autoscroll
                    // won't try to remove an already-dead source
                    *source_id_ref.borrow_mut() = None;
                    glib::ControlFlow::Break
                }
            });

        *self.scroll_source_id.borrow_mut() = Some(source_id);
    }

    pub fn stop_autoscroll(&self, window: &gtk4::Window) {
        if let Some(source_id) = self.scroll_source_id.borrow_mut().take() {
            source_id.remove();
        }
        // Release the screen inhibition
        if let Some(cookie) = self.inhibit_cookie.take() {
            if let Some(app) = window.application() {
                app.uninhibit(cookie);
            }
        }
    }

    pub fn set_scroll_speed(&self, ms: u32, window: &gtk4::Window) {
        self.scroll_speed_ms.set(ms.max(10));
        if self.scroll_source_id.borrow().is_some() {
            self.start_autoscroll(window);
        }
    }

}
