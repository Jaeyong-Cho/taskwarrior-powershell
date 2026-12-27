//! Text in columns, laid out and wrapped as the official program does, without its colours.

use unicode_width::UnicodeWidthChar;

use crate::error::{Result, fail};

pub struct Column {
    pub label: String,
    /// The width of the longest word, and of the longest value. A column whose values are all
    /// empty has 0 for the first.
    pub min: usize,
    pub ideal: usize,
    /// Whether the values are aligned to the right.
    pub right: bool,
}

pub struct Table {
    /// How wide all of it may be.
    pub width: usize,
    pub indent: usize,
    pub row_padding: usize,
    pub column_padding: usize,
    pub labels: bool,
    pub empty_columns: bool,
    pub hyphenate: bool,
    /// 0 is no limit.
    pub max_rows: usize,
    pub max_lines: usize,
}

impl Table {
    /// `cell` gives the lines of one row in one column, and `breaks` whether a blank line goes
    /// before a row.
    pub fn render(
        &self,
        mut columns: Vec<Column>,
        rows: usize,
        cell: impl Fn(usize, usize, usize) -> Vec<String>,
        breaks: impl Fn(usize) -> bool,
    ) -> Result<String> {
        // The indexes of the columns that are shown.
        let shown: Vec<usize> = (0..columns.len())
            .filter(|&column| self.empty_columns || columns[column].min != 0)
            .collect();
        for column in &mut columns {
            column.min = column.min.max(width(&column.label));
            column.ideal = column.ideal.max(column.min);
        }
        let widths = self.widths(&columns, &shown)?;

        let mut out = String::new();
        let mut lines = 0;
        let indent = " ".repeat(self.indent + self.row_padding);
        let between = " ".repeat(self.column_padding);
        // Adds one line, and says whether there is room for more.
        let mut push = |cells: Vec<String>| {
            let mut line = format!("{indent}{}", cells.join(&between));
            line.truncate(line.trim_end_matches(' ').len());
            out.push_str(&line);
            out.push('\n');
            lines += 1;
            self.max_lines == 0 || lines < self.max_lines
        };

        if self.labels {
            let headers = shown.iter().zip(&widths);
            let labels = headers.map(|(&column, &width)| left(&columns[column].label, width));
            if !push(labels.collect())
                || !push(widths.iter().map(|&width| "-".repeat(width)).collect())
            {
                return Ok(out);
            }
        }
        for row in 0..rows {
            if self.max_rows != 0 && row == self.max_rows {
                break;
            }
            if row > 0 && breaks(row) && !push(Vec::new()) {
                break;
            }
            let cells: Vec<Vec<String>> = shown
                .iter()
                .zip(&widths)
                .map(|(&column, &width)| cell(row, column, width))
                .collect();
            let height = cells.iter().map(Vec::len).max().unwrap_or(0);
            for line in 0..height {
                let parts = cells.iter().zip(&shown).zip(&widths);
                let parts = parts.map(|((cell, &column), &width)| {
                    let text = cell.get(line).map_or("", String::as_str);
                    if columns[column].right {
                        right(text, width)
                    } else {
                        left(text, width)
                    }
                });
                if !push(parts.collect()) {
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }

    /// The width of each column that is shown.
    fn widths(&self, columns: &[Column], shown: &[usize]) -> Result<Vec<usize>> {
        let minimal: Vec<usize> = shown.iter().map(|&column| columns[column].min).collect();
        let ideal: Vec<usize> = shown.iter().map(|&column| columns[column].ideal).collect();
        let extra = self.indent
            + 2 * self.row_padding
            + shown.len().saturating_sub(1) * self.column_padding;
        if ideal.iter().sum::<usize>() + extra <= self.width {
            return Ok(ideal);
        }
        let needed = minimal.iter().sum::<usize>() + extra;
        let mut widths = minimal.clone();
        if needed <= self.width {
            // One cell at a time to each column that could use more.
            let mut spare = self.width - needed;
            let mut grew = true;
            while spare > 0 && grew {
                grew = false;
                for (width, &ideal) in widths.iter_mut().zip(&ideal) {
                    if spare > 0 && *width < ideal {
                        *width += 1;
                        spare -= 1;
                        grew = true;
                    }
                }
            }
            return Ok(widths);
        }
        // Too narrow: the widest column gives way, or the two widest, found as the official
        // program finds them.
        let over = needed - self.width;
        let (mut longest, mut second) = (0, 0);
        for (column, &width) in minimal.iter().enumerate() {
            if width > minimal[longest] {
                (longest, second) = (column, longest);
            } else if width > minimal[second] {
                second = column;
            }
        }
        let difference = minimal[longest] - minimal[second];
        if longest != second && over <= difference {
            widths[longest] -= over;
            return Ok(widths);
        }
        widths[longest] -= difference;
        let over = over - difference;
        if over + 4 > widths[longest] + widths[second] {
            return fail(format!(
                "The report has a minimum width of {needed} and does not fit in the available width of {}.",
                self.width
            ));
        }
        widths[longest] = widths[longest].saturating_sub(over.div_ceil(2));
        widths[second] = widths[second].saturating_sub(over.div_ceil(2));
        Ok(widths)
    }

    pub fn wrap(&self, text: &str, width: usize) -> Vec<String> {
        wrap(text, width, self.hyphenate)
    }
}

fn character_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// How many cells the text takes on a terminal. Korean characters take two.
pub fn width(text: &str) -> usize {
    text.chars().map(character_width).sum()
}

pub fn longest_word(text: &str) -> usize {
    text.split(' ').map(width).max().unwrap_or(0)
}

fn left(text: &str, to: usize) -> String {
    format!("{text}{}", " ".repeat(to.saturating_sub(width(text))))
}

fn right(text: &str, to: usize) -> String {
    format!("{}{text}", " ".repeat(to.saturating_sub(width(text))))
}

/// Breaks the text into lines of at most `limit` cells: at newlines, else after a word, else
/// inside one.
fn wrap(text: &str, limit: usize, hyphenate: bool) -> Vec<String> {
    // A character wider than the whole line is shown as a dot.
    let characters: Vec<char> = text
        .chars()
        .map(|c| {
            if character_width(c) > limit.max(1) {
                '.'
            } else {
                c
            }
        })
        .collect();
    let mut lines = Vec::new();
    let mut start = 0;
    while start < characters.len() {
        let (line, next) = line_from(&characters, start, limit, hyphenate);
        lines.push(line);
        start = next;
    }
    lines
}

/// The line that starts at `start`, and where the next one starts.
fn line_from(text: &[char], start: usize, limit: usize, hyphenate: bool) -> (String, usize) {
    let line = |end: usize| text[start..end].iter().collect::<String>();
    // Where the last word ended, and where the spaces that are still running began.
    let (mut word_end, mut spaces) = (None, None);
    // The last two characters that take room.
    let (mut last, mut before_last) = (None, None);
    let mut used = 0;
    let mut previous = None;
    for (at, &c) in text.iter().enumerate().skip(start) {
        if c == '\n' || c == '\0' {
            return (line(spaces.unwrap_or(at)), at + 1);
        }
        if c == ' ' {
            if at > start && previous != Some(' ') {
                word_end = Some(at);
            }
            if at == start || previous != Some(' ') {
                spaces = Some(at);
            }
        }
        previous = Some(c);
        let size = character_width(c).min(limit);
        if used + size <= limit {
            if size > 0 {
                (before_last, last) = (last, Some(at));
            }
            if c != ' ' {
                spaces = None;
            }
            used += size;
            continue;
        }
        if let Some(end) = word_end {
            return (line(end), end + 1);
        }
        if spaces.is_some() {
            return (String::new(), at);
        }
        if hyphenate {
            // The hyphen takes the place of the character before it, unless there is room.
            let cut = if used < limit { Some(at) } else { last };
            let hyphened = cut.filter(|&cut| {
                (cut == at || used > character_width(text[cut]))
                    && !(Some(cut) == last && before_last.is_some_and(|i| text[i] == ' '))
            });
            if let Some(cut) = hyphened {
                return (line(cut) + "-", cut);
            }
        }
        return (line(at), at);
    }
    (line(spaces.unwrap_or(text.len())), text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean_takes_two_cells() {
        assert_eq!(width("한글 ab"), 7);
    }

    #[test]
    fn text_wraps_at_words_and_inside_long_ones() {
        assert_eq!(wrap("aa bb  cc\ndd", 5, true), ["aa bb", " cc", "dd"]);
        assert_eq!(wrap("abcdefg", 4, true), ["abc-", "defg"]);
        assert_eq!(wrap("abcdefg", 4, false), ["abcd", "efg"]);
        assert_eq!(wrap("한글작업", 5, false), ["한글", "작업"]);
    }
}
