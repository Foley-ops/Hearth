//! Compare a student's final answer with the key by value, not by string. Integers, decimals,
//! fractions, mixed numbers, negatives, percents and simple expressions (+ - * / ^ and
//! parentheses) become exact rationals; anything else compares as trimmed, case-folded text.

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

pub type Q = BigRational;

fn clean(s: &str) -> String {
    s.trim()
        .replace(['−', '–'], "-")
        .replace(['×', '·'], "*")
        .replace('÷', "/")
        .trim_start_matches('$')
        .trim()
        .to_string()
}

/// `a b/c` (optionally negative), e.g. `1 1/2`, `-2 3/4`.
fn mixed(s: &str) -> Option<Q> {
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r.trim_start()),
        None => (false, s),
    };
    let mut parts = rest.split_whitespace();
    let whole: BigInt = parts.next()?.parse().ok()?;
    let frac = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let (n, d) = frac.split_once('/')?;
    let (n, d): (BigInt, BigInt) = (n.parse().ok()?, d.parse().ok()?);
    if d.is_zero() || n.is_negative() {
        return None;
    }
    let v = Q::from_integer(whole) + Q::new(n, d);
    Some(if neg { -v } else { v })
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn expr(&mut self) -> Option<Q> {
        let mut v = self.term()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if c == b'+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn term(&mut self) -> Option<Q> {
        let mut v = self.factor()?;
        while let Some(c @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let r = self.factor()?;
            if c == b'*' {
                v *= r;
            } else {
                if r.is_zero() {
                    return None;
                }
                v /= r;
            }
        }
        Some(v)
    }
    fn factor(&mut self) -> Option<Q> {
        let base = self.unary()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let e = self.factor()?;
            if !e.is_integer() {
                return None;
            }
            let n = e.to_integer().to_i32()?;
            if n.abs() > 64 || (n < 0 && base.is_zero()) {
                return None;
            }
            return Some(if n >= 0 { pow(&base, n as u32) } else { pow(&base, (-n) as u32).recip() });
        }
        Some(base)
    }
    fn unary(&mut self) -> Option<Q> {
        match self.peek()? {
            b'-' => {
                self.i += 1;
                Some(-self.unary()?)
            }
            b'+' => {
                self.i += 1;
                self.unary()
            }
            _ => self.primary(),
        }
    }
    fn primary(&mut self) -> Option<Q> {
        let v = if self.peek()? == b'(' {
            self.i += 1;
            let v = self.expr()?;
            if self.peek()? != b')' {
                return None;
            }
            self.i += 1;
            v
        } else {
            self.number()?
        };
        if self.peek() == Some(b'%') {
            self.i += 1;
            return Some(v / Q::from_integer(BigInt::from(100)));
        }
        Some(v)
    }
    fn number(&mut self) -> Option<Q> {
        self.ws();
        let start = self.i;
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.' || self.s[self.i] == b',')
        {
            self.i += 1;
        }
        let raw = std::str::from_utf8(&self.s[start..self.i]).ok()?;
        decimal(raw)
    }
}

fn pow(b: &Q, e: u32) -> Q {
    let mut r = Q::one();
    for _ in 0..e {
        r *= b.clone();
    }
    r
}

/// `12`, `0.5`, `.5`, `1,000.25` (commas only as thousands separators).
fn decimal(raw: &str) -> Option<Q> {
    if raw.is_empty() || raw == "." {
        return None;
    }
    let s = if raw.contains(',') {
        let int_part = raw.split('.').next()?;
        let groups: Vec<&str> = int_part.split(',').collect();
        if groups[0].is_empty() || groups[0].len() > 3 || groups[1..].iter().any(|g| g.len() != 3) {
            return None;
        }
        raw.replace(',', "")
    } else {
        raw.to_string()
    };
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    if frac.contains('.') {
        return None;
    }
    let digits = format!("{}{}", if int.is_empty() { "0" } else { int }, frac);
    let n: BigInt = digits.parse().ok()?;
    let d = num_traits::pow(BigInt::from(10), frac.len());
    Some(Q::new(n, d))
}

/// Parse an answer to an exact value, if it is numeric.
pub fn value(s: &str) -> Option<Q> {
    let c = clean(s);
    if c.is_empty() {
        return None;
    }
    if let Some(m) = mixed(&c) {
        return Some(m);
    }
    let mut p = Parser { s: c.as_bytes(), i: 0 };
    let v = p.expr()?;
    p.ws();
    (p.i == c.len()).then_some(v)
}

/// Is a written fraction (or mixed number) reduced? Integers and decimals always pass.
pub fn in_lowest_terms(s: &str) -> bool {
    let c = clean(s);
    let frac = c.split_whitespace().last().unwrap_or("");
    match frac.split_once('/') {
        Some((n, d)) => match (n.trim_start_matches('-').parse::<BigInt>(), d.parse::<BigInt>()) {
            (Ok(n), Ok(d)) => num_integer::Integer::gcd(&n, &d).is_one(),
            _ => true,
        },
        None => true,
    }
}

fn text_norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Does `answer` match `key`?
pub fn matches(answer: &str, key: &str, require_lowest_terms: bool) -> bool {
    match (value(answer), value(key)) {
        (Some(a), Some(k)) => a == k && (!require_lowest_terms || in_lowest_terms(answer)),
        _ => !answer.trim().is_empty() && text_norm(answer) == text_norm(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        // (answer, key, lowest terms required, expected)
        let cases: &[(&str, &str, bool, bool)] = &[
            ("3/6", "1/2", false, true),
            ("3/6", "1/2", true, false),
            ("1/2", "1/2", true, true),
            ("0.5", "1/2", false, true),
            ("0.5", "1/2", true, true),
            (".5", "1/2", false, true),
            ("1 1/2", "3/2", false, true),
            ("1 1/2", "1.5", false, true),
            ("-1 1/2", "-3/2", false, true),
            ("1 2/4", "3/2", true, false),
            ("1 2/4", "3/2", false, true),
            ("-7", "-7", false, true),
            ("−7", "-7", false, true),
            ("7", "-7", false, false),
            ("42", "42.0", false, true),
            ("42", "42.01", false, false),
            ("50%", "1/2", false, true),
            ("12.5%", "1/8", false, true),
            ("2+3", "5", false, true),
            ("2 + 3 * 4", "14", false, true),
            ("(2+3)*4", "20", false, true),
            ("2^3", "8", false, true),
            ("2^-1", "1/2", false, true),
            ("3^2^2", "81", false, true),
            ("-2^2", "4", false, true),
            ("6/4", "3/2", false, true),
            ("6/4", "3/2", true, false),
            ("10/2", "5", true, false),
            ("1,000", "1000", false, true),
            ("1,000.5", "2001/2", false, true),
            ("1,00", "100", false, false),
            ("3 × 4", "12", false, true),
            ("12 ÷ 4", "3", false, true),
            ("$12", "12", false, true),
            ("1/0", "1", false, false),
            ("0", "0/5", false, true),
            ("0.333", "1/3", false, false),
            ("1/3", "2/6", false, true),
            ("  7 ", "7", false, true),
            ("Paris", "paris", false, true),
            ("New  York", "new york", false, true),
            ("north", "south", false, false),
            ("", "0", false, false),
            ("   ", "", false, false),
            ("2..5", "2.5", false, false),
            ("((2)", "2", false, false),
            ("4/2", "2", false, true),
            ("-0.25", "-1/4", false, true),
            ("+3", "3", false, true),
        ];
        assert!(cases.len() >= 40);
        for (a, k, lt, want) in cases {
            assert_eq!(matches(a, k, *lt), *want, "answer {a:?} key {k:?} lowest={lt}");
        }
    }

    #[test]
    fn values() {
        assert_eq!(value("1 1/2"), Some(Q::new(3.into(), 2.into())));
        assert_eq!(value("abc"), None);
        assert!(in_lowest_terms("2/3"));
        assert!(!in_lowest_terms("4/6"));
    }
}
