//! Sums typed into Spotlight, worked out as they're typed: "12*3" or "(1+2)^3 / 4".

/// Works out `text` if it's a sum, as "12*3" or "(1+2)^3 / 4": the answer, formatted.
pub fn calculate(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' | 'x' | 'X' => '*',
            '÷' => '/',
            ',' => '.',
            c => c,
        })
        .collect();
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
        let mut value = self.term()?;
        loop {
            if self.eat('+') {
                value += self.term()?;
            } else if self.eat('-') {
                value -= self.term()?;
            } else {
                return Some(value);
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut value = self.power()?;
        loop {
            if self.eat('*') {
                value *= self.power()?;
            } else if self.eat('/') {
                value /= self.power()?;
            } else if self.eat('%') {
                // "50%" alone is a percentage; "7 % 3" a remainder.
                match self.peek() {
                    Some(c) if c.is_ascii_digit() || c == '(' || c == '.' => {
                        value %= self.power()?
                    }
                    _ => value /= 100.0,
                }
            } else {
                return Some(value);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.eat('^') {
            // Right to left: 2^3^2 is 2^9.
            return Some(base.powf(self.nested(Self::power)?));
        }
        Some(base)
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.nested(Self::unary)?);
        }
        if self.eat('+') {
            return self.nested(Self::unary);
        }
        self.atom()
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
