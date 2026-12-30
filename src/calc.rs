//! Sums typed into Spotlight, worked out as they're typed: "12*3" or "(1+2)^3 / 4".

use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_STHOUSAND};
use windows::core::PCWSTR;

/// Works out `text` if it's a sum, as "12*3" or "(1+2)^3 / 4": the answer, formatted.
pub fn calculate(text: &str) -> Option<String> {
    calculate_grouped(text, thousands_mark())
}

/// The mark Windows puts between thousands, for the user's region.
fn thousands_mark() -> char {
    let mut mark = [0u16; 8];
    unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_STHOUSAND, Some(&mut mark)) };
    char::from_u32(mark[0].into()).unwrap_or(',')
}

/// `calculate`, where `thousands` is the mark between thousands.
fn calculate_grouped(text: &str, thousands: char) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' | 'x' | 'X' => '*',
            '÷' => '/',
            c => c,
        })
        .collect();
    let text = plain_numbers(&text, thousands);
    // A plain number isn't a sum, and neither is anything with no number in it.
    if !text.chars().any(|c| c.is_ascii_digit()) || !text.chars().any(|c| "+-*/^%(".contains(c)) {
        return None;
    }
    let mut parser = Sum {
        chars: text.chars().collect(),
        at: 0,
        depth: 0,
    };
    let value = parser.expression()?;
    if parser.at != parser.chars.len() || !value.is_finite() {
        return None;
    }
    Some(format_number(value))
}

/// `text` with each number written as Rust reads it: no marks between thousands, and a dot
/// before the decimals.
fn plain_numbers(text: &str, thousands: char) -> String {
    let part = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(part) {
        plain.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        plain.push_str(&plain_number(&rest[..end], thousands));
        rest = &rest[end..];
    }
    plain.push_str(rest);
    plain
}

fn plain_number(number: &str, thousands: char) -> String {
    let as_decimal = || number.replace(',', ".");
    // With both marks, or one of them more than once, the thousands' mark is clear. A single
    // one could be either, so it goes by the region's.
    let dots = number.matches('.').count();
    let commas = number.matches(',').count();
    let mark = match (dots, commas) {
        (0, 0) => return number.to_owned(),
        (0, 1) | (1, 0) => thousands,
        (_, 0) => '.',
        (0, _) => ',',
        _ if number.rfind('.') > number.rfind(',') => ',',
        _ => '.',
    };
    let decimal = if mark == '.' { ',' } else { '.' };
    let (whole, fraction) = match number.split_once(decimal) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (number, None),
    };
    let mut groups = whole.split(mark);
    let first = groups.next().unwrap_or_default();
    let grouped = (1..=3).contains(&first.len())
        && !first.starts_with('0')
        && whole.contains(mark)
        && groups.all(|group| group.len() == 3);
    if !grouped {
        return as_decimal();
    }
    let whole = whole.replace(mark, "");
    match fraction {
        Some(fraction) => format!("{whole}.{fraction}"),
        None => whole,
    }
}

fn format_number(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let text = format!("{value:.10}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

struct Sum {
    chars: Vec<char>,
    at: usize,
    /// How many brackets, signs and powers are open, which each go a level deeper.
    depth: usize,
}

/// The deepest a sum may nest: far past anything typed by hand, and short of what would
/// overflow the stack.
const MOST_DEPTH: usize = 100;

impl Sum {
    /// Runs `inner` one level deeper, unless the sum is nested too far to read.
    fn nested(&mut self, inner: impl FnOnce(&mut Self) -> Option<f64>) -> Option<f64> {
        if self.depth >= MOST_DEPTH {
            return None;
        }
        self.depth += 1;
        let value = inner(self);
        self.depth -= 1;
        value
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn expression(&mut self) -> Option<f64> {
        let (mut value, _) = self.term()?;
        loop {
            let sign = if self.eat('+') {
                1.0
            } else if self.eat('-') {
                -1.0
            } else {
                return Some(value);
            };
            let (term, percentage) = self.term()?;
            // "50 + 24%" adds 24% of the 50, as on a phone's calculator.
            value += sign * if percentage { value * term } else { term };
        }
    }

    /// A product or quotient, and whether it is nothing but a percentage, as "24%".
    fn term(&mut self) -> Option<(f64, bool)> {
        let mut value = self.unary()?;
        let mut percentage = false;
        loop {
            if self.eat('*') {
                value *= self.unary()?;
                percentage = false;
            } else if self.eat('/') {
                value /= self.unary()?;
                percentage = false;
            } else if self.eat('%') {
                // "50%" alone is a percentage; "7 % 3" a remainder.
                match self.peek() {
                    Some(c) if c.is_ascii_digit() || c == '(' || c == '.' => {
                        value %= self.unary()?;
                        percentage = false;
                    }
                    _ => {
                        value /= 100.0;
                        percentage = true;
                    }
                }
            } else {
                return Some((value, percentage));
            }
        }
    }

    /// A sign binds looser than a power: -2^2 is -4.
    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.nested(Self::unary)?);
        }
        if self.eat('+') {
            return self.nested(Self::unary);
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.eat('^') {
            // Right to left: 2^3^2 is 2^9.
            return Some(base.powf(self.nested(Self::unary)?));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.nested(Self::expression)?;
            // A sum still being typed may not have closed its brackets yet.
            self.eat(')');
            return Some(value);
        }
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        let number: String = self.chars[start..self.at].iter().collect();
        number.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_nested_too_deep_is_not_a_sum() {
        for opener in ["(", "-", "+"] {
            let sum = format!("{}1+2", opener.repeat(5000));
            assert_eq!(calculate(&sum), None, "{opener}");
        }
        assert_eq!(calculate(&format!("1{}", "^2".repeat(5000))), None);
    }

    #[test]
    fn a_sum_nested_by_hand_still_works() {
        assert_eq!(calculate("((1+2)*(3+4))").as_deref(), Some("21"));
        assert_eq!(calculate("2^3^2").as_deref(), Some("512"));
        assert_eq!(calculate("-(-3)+1").as_deref(), Some("4"));
    }

    #[test]
    fn marks_between_thousands_are_not_decimals() {
        let sum = |text, mark| calculate_grouped(text, mark);
        assert_eq!(sum("1,000*3", ',').as_deref(), Some("3000"));
        assert_eq!(sum("1.000*3", '.').as_deref(), Some("3000"));
        assert_eq!(sum("1,5*2", ',').as_deref(), Some("3"));
        assert_eq!(sum("1,5*2", '.').as_deref(), Some("3"));
        assert_eq!(sum("1.5*2", '.').as_deref(), Some("3"));
        assert_eq!(sum("0,125*8", ',').as_deref(), Some("1"));
        assert_eq!(sum("1,234.5*2", '.').as_deref(), Some("2469"));
        assert_eq!(sum("1.234,5*2", ',').as_deref(), Some("2469"));
        assert_eq!(sum("1,000,000+1", '.').as_deref(), Some("1000001"));
        assert_eq!(sum("1,00,0+1", ','), None);
    }

    #[test]
    fn a_percentage_added_or_taken_is_of_what_came_before() {
        assert_eq!(calculate("50+24%").as_deref(), Some("62"));
        assert_eq!(calculate("200 - 10%").as_deref(), Some("180"));
        assert_eq!(calculate("50+24%*2").as_deref(), Some("50.48"));
        assert_eq!(calculate("200*10%").as_deref(), Some("20"));
    }

    #[test]
    fn a_power_is_taken_before_its_sign() {
        assert_eq!(calculate("-2^2").as_deref(), Some("-4"));
        assert_eq!(calculate("(-2)^2").as_deref(), Some("4"));
        assert_eq!(calculate("2^-1").as_deref(), Some("0.5"));
    }

    #[test]
    fn sums_are_worked_out() {
        assert_eq!(calculate("12*3").as_deref(), Some("36"));
        assert_eq!(calculate("(1+2)^2 / 4").as_deref(), Some("2.25"));
        assert_eq!(calculate("2^3^2").as_deref(), Some("512"));
        assert_eq!(calculate("-4 + 10").as_deref(), Some("6"));
        assert_eq!(calculate("50%").as_deref(), Some("0.5"));
        assert_eq!(calculate("7 % 3").as_deref(), Some("1"));
        assert_eq!(calculate("3 x 4").as_deref(), Some("12"));
        assert_eq!(calculate("1/3").as_deref(), Some("0.3333333333"));
        assert_eq!(calculate("(2+3"), Some("5".into()));
        assert_eq!(calculate("42"), None);
        assert_eq!(calculate("steam"), None);
        assert_eq!(calculate("1/0"), None);
        assert_eq!(calculate("2+"), None);
    }
}
