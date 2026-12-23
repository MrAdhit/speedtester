//! Renders live test results in an inline `ratatui` viewport that stays in terminal history.

use std::io;
use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::crossterm::terminal::disable_raw_mode;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Stylize;
use ratatui::text::Text;
use ratatui::widgets::{Cell, Paragraph, Row, StatefulWidget, Table, TableState, Widget};
use ratatui::{DefaultTerminal, TerminalOptions, Viewport};
use tokio::task::JoinHandle;

use crate::results::{Results, ServerResult, Speed, UNSTABLE_NOTE};

const REDRAW_INTERVAL: Duration = Duration::from_millis(100);
const HEADER_HEIGHT: u16 = 1;
const NOTE_HEIGHT: u16 = 2;
const COLUMN_WIDTHS: [Constraint; 5] = [
    Constraint::Max(28),
    Constraint::Max(28),
    Constraint::Length(7),
    Constraint::Length(11),
    Constraint::Length(11),
];

#[derive(PartialEq)]
pub enum Outcome {
    Finished,
    Quit,
}

/// Draws `results` until `tests` finishes or the user presses `Ctrl+C`, `q`, or `Esc`.
///
/// Reserves space for at most `most_rows` result rows.
pub fn show_until_finished(
    results: &Results,
    most_rows: usize,
    tests: &JoinHandle<()>,
) -> io::Result<Outcome> {
    // Reserve one extra line for the cursor position after the final draw.
    let height = HEADER_HEIGHT + most_rows as u16 + NOTE_HEIGHT + 1;
    let mut terminal = ratatui::try_init_with_options(TerminalOptions {
        viewport: Viewport::Inline(height),
    })?;

    let outcome = redraw_until_finished(&mut terminal, results, tests);
    let last_draw = leave_results_on_screen(&mut terminal, &results.lock());

    // Call `disable_raw_mode` instead of `ratatui::restore` because `try_init_with_options` with
    // `Viewport::Inline` never enters the alternate screen, and `ratatui::restore` sends
    // `LeaveAlternateScreen`.
    disable_raw_mode()?;
    last_draw?;
    outcome
}

fn redraw_until_finished(
    terminal: &mut DefaultTerminal,
    results: &Results,
    tests: &JoinHandle<()>,
) -> io::Result<Outcome> {
    while !tests.is_finished() {
        terminal.draw(|frame| render(&results.lock(), frame.area(), frame.buffer_mut()))?;

        if event::poll(REDRAW_INTERVAL)?
            && let Event::Key(key) = event::read()?
            && is_quit_key(key)
        {
            return Ok(Outcome::Quit);
        }
    }
    Ok(Outcome::Finished)
}

fn is_quit_key(key: KeyEvent) -> bool {
    let is_ctrl_c = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    key.is_press() && (is_ctrl_c || matches!(key.code, KeyCode::Char('q') | KeyCode::Esc))
}

/// Draws the final table and moves the cursor below the rendered lines.
fn leave_results_on_screen(
    terminal: &mut DefaultTerminal,
    results: &[ServerResult],
) -> io::Result<()> {
    let viewport = terminal.get_frame().area();
    let content_height = content_height(results);

    if content_height < viewport.height {
        terminal.draw(|frame| render(results, frame.area(), frame.buffer_mut()))?;
        let viewport = terminal.get_frame().area();
        terminal.set_cursor_position(Position::new(0, viewport.y + content_height))
    } else {
        // Write the table into scrollback when its height does not fit in the viewport.
        terminal.insert_before(content_height, |buffer| {
            render(results, buffer.area, buffer)
        })?;
        let viewport = terminal.get_frame().area();
        terminal.set_cursor_position(viewport.as_position())
    }
}

fn content_height(results: &[ServerResult]) -> u16 {
    let note_height = if results.iter().any(ServerResult::is_unstable) {
        NOTE_HEIGHT
    } else {
        0
    };
    HEADER_HEIGHT + results.len() as u16 + note_height
}

fn render(results: &[ServerResult], area: Rect, buffer: &mut Buffer) {
    let table_height = HEADER_HEIGHT + results.len() as u16;
    let [table_area, note_area] =
        Layout::vertical([Constraint::Length(table_height), Constraint::Fill(1)]).areas(area);

    let header = Row::new([
        Cell::from("Location"),
        Cell::from("Server"),
        right_aligned("Latency"),
        right_aligned("Download"),
        right_aligned("Upload"),
    ]);
    let rows = results.iter().enumerate().map(|(index, result)| {
        let is_same_location = index > 0 && results[index - 1].location == result.location;
        result_row(
            result,
            if is_same_location {
                ""
            } else {
                &result.location
            },
        )
    });
    let table = Table::new(rows, COLUMN_WIDTHS)
        .header(header.bold())
        .column_spacing(2);

    // Selecting the latest started row makes `Table` scroll to it if the viewport is shorter.
    let current_test = results.iter().rposition(ServerResult::has_started);
    let mut state = TableState::new().with_selected(current_test);
    StatefulWidget::render(table, table_area, buffer, &mut state);

    if results.iter().any(ServerResult::is_unstable) {
        Paragraph::new(format!("\n{UNSTABLE_NOTE}")).render(note_area, buffer);
    }
}

fn result_row<'a>(result: &'a ServerResult, location: &'a str) -> Row<'a> {
    if let Some(error) = &result.error {
        let other_columns = COLUMN_WIDTHS.len() as u16 - 1;
        let error = Cell::from(error.as_str()).red().column_span(other_columns);
        return Row::new([Cell::from(location), error]);
    }

    Row::new([
        Cell::from(location),
        Cell::from(result.server.as_str()),
        right_aligned(result.latency_text()),
        speed_cell(result.download),
        speed_cell(result.upload),
    ])
}

fn speed_cell(speed: Speed) -> Cell<'static> {
    let cell = right_aligned(speed.to_string());
    if matches!(speed, Speed::Measuring(_)) {
        cell.dim()
    } else {
        cell
    }
}

fn right_aligned<'a>(text: impl Into<Text<'a>>) -> Cell<'a> {
    Cell::from(text.into().right_aligned())
}
