//! Formula fields: a small, safe expression language over a record's number,
//! currency, percent, date and other formula fields.
//!
//! ```text
//! expr    := term (("+" | "-") term)*
//! term    := unary (("*" | "/") unary)*
//! unary   := "-" unary | primary
//! primary := number | field | call | "(" expr ")"
//! call    := name "(" [expr ("," expr)*] ")"
//! ```
//!
//! Functions: `round(x)` / `round(x, places)`, `min(a, b, …)`, `max(a, b, …)`,
//! `abs(x)` and `days(from, to)` — whole days between two date fields.
//! A missing value or a division by zero makes the result empty, never an
//! error, so a formula can always be saved. The frontend has an identical
//! evaluator for live previews (`frontend/lib/custom.ts`).

use chrono::NaiveDate;

const MAX_LEN: usize = 500;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Field(String),
    Neg(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    if src.len() > MAX_LEN {
        return Err(format!("must be at most {MAX_LEN} characters"));
    }
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            out.push(Tok::Num(s.parse().map_err(|_| format!("`{s}` is not a number"))?));
        } else if c.is_ascii_lowercase() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_lowercase() || chars[i].is_ascii_digit() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
        } else if "+-*/(),".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else {
            return Err(format!("unexpected `{c}`"));
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat(&mut self, op: char) -> bool {
        if self.peek() == Some(&Tok::Op(op)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("is nested too deeply".into());
        }
        let mut left = self.term()?;
        while let Some(Tok::Op(c @ ('+' | '-'))) = self.peek() {
            let op = *c;
            self.pos += 1;
            left = Expr::Bin(op, Box::new(left), Box::new(self.term()?));
        }
        self.depth -= 1;
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        while let Some(Tok::Op(c @ ('*' | '/'))) = self.peek() {
            let op = *c;
            self.pos += 1;
            left = Expr::Bin(op, Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat('-') {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err("is nested too deeply".into());
            }
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Neg(Box::new(e)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                Ok(Expr::Num(n))
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                if !self.eat('(') {
                    return Ok(Expr::Field(name));
                }
                let mut args = Vec::new();
                if !self.eat(')') {
                    loop {
                        args.push(self.expr()?);
                        if self.eat(')') {
                            break;
                        }
                        if !self.eat(',') {
                            return Err(format!("expected `,` or `)` in {name}(…)"));
                        }
                    }
                }
                check_call(&name, &args)?;
                Ok(Expr::Call(name, args))
            }
            Some(Tok::Op('(')) => {
                self.pos += 1;
                let e = self.expr()?;
                if !self.eat(')') {
                    return Err("is missing a `)`".into());
                }
                Ok(e)
            }
            Some(Tok::Op(c)) => Err(format!("unexpected `{c}`")),
            None => Err("ends too early".into()),
        }
    }
}

fn check_call(name: &str, args: &[Expr]) -> Result<(), String> {
    let ok = match name {
        "round" => (1..=2).contains(&args.len()),
        "abs" => args.len() == 1,
        "min" | "max" => !args.is_empty() && args.len() <= 20,
        "days" => args.len() == 2 && args.iter().all(|a| matches!(a, Expr::Field(_))),
        _ => return Err(format!("unknown function `{name}`")),
    };
    if ok {
        Ok(())
    } else if name == "days" {
        Err("days(from, to) takes two date fields".into())
    } else {
        Err(format!("wrong number of arguments for {name}(…)"))
    }
}

/// Parse a formula. Errors are short phrases for "Formula …".
pub fn parse(src: &str) -> Result<Expr, String> {
    let toks = lex(src)?;
    if toks.is_empty() {
        return Err("is empty".into());
    }
    let mut p = Parser { toks, pos: 0, depth: 0 };
    let e = p.expr()?;
    if p.pos != p.toks.len() {
        return Err("has something extra at the end".into());
    }
    Ok(e)
}

/// Field keys a formula reads, and which of them `days()` needs to be dates.
pub fn references(e: &Expr) -> (Vec<String>, Vec<String>) {
    fn walk(e: &Expr, nums: &mut Vec<String>, dates: &mut Vec<String>) {
        match e {
            Expr::Num(_) => {}
            Expr::Field(f) => nums.push(f.clone()),
            Expr::Neg(x) => walk(x, nums, dates),
            Expr::Bin(_, a, b) => {
                walk(a, nums, dates);
                walk(b, nums, dates);
            }
            Expr::Call(name, args) if name == "days" => {
                for a in args {
                    if let Expr::Field(f) = a {
                        dates.push(f.clone());
                    }
                }
            }
            Expr::Call(_, args) => args.iter().for_each(|a| walk(a, nums, dates)),
        }
    }
    let (mut nums, mut dates) = (Vec::new(), Vec::new());
    walk(e, &mut nums, &mut dates);
    nums.dedup();
    dates.dedup();
    (nums, dates)
}

/// A field's value as the evaluator sees it.
pub enum Input {
    Num(f64),
    Date(NaiveDate),
}

/// Evaluate; `None` when a value is missing or the maths is undefined.
pub fn eval(e: &Expr, get: &dyn Fn(&str) -> Option<Input>) -> Option<f64> {
    let v = match e {
        Expr::Num(n) => *n,
        Expr::Field(f) => match get(f)? {
            Input::Num(n) => n,
            Input::Date(_) => return None,
        },
        Expr::Neg(x) => -eval(x, get)?,
        Expr::Bin(op, a, b) => {
            let (a, b) = (eval(a, get)?, eval(b, get)?);
            match op {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                _ if b == 0.0 => return None,
                _ => a / b,
            }
        }
        Expr::Call(name, args) => match name.as_str() {
            "round" => {
                let x = eval(&args[0], get)?;
                let places = match args.get(1) {
                    Some(p) => eval(p, get)?.clamp(0.0, 6.0).trunc() as i32,
                    None => 0,
                };
                round_to(x, places)
            }
            "abs" => eval(&args[0], get)?.abs(),
            "min" | "max" => {
                let vals: Option<Vec<f64>> = args.iter().map(|a| eval(a, get)).collect();
                let vals = vals?;
                let pick = if name == "min" { f64::min } else { f64::max };
                vals.into_iter().reduce(pick)?
            }
            "days" => {
                let date = |a: &Expr| match a {
                    Expr::Field(f) => match get(f)? {
                        Input::Date(d) => Some(d),
                        Input::Num(_) => None,
                    },
                    _ => None,
                };
                (date(&args[1])? - date(&args[0])?).num_days() as f64
            }
            _ => return None,
        },
    };
    v.is_finite().then_some(v)
}

/// Round half away from zero to `places` decimals.
pub fn round_to(x: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    let r = (x * f).abs().round() / f;
    if x < 0.0 { -r } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, vals: &[(&str, f64)]) -> Option<f64> {
        let e = parse(src).unwrap();
        eval(&e, &|k| vals.iter().find(|(n, _)| *n == k).map(|(_, v)| Input::Num(*v)))
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(run("1 + 2 * 3", &[]), Some(7.0));
        assert_eq!(run("(1 + 2) * 3", &[]), Some(9.0));
        assert_eq!(run("-2 * -3", &[]), Some(6.0));
        assert_eq!(run("10 - 4 - 3", &[]), Some(3.0));
        assert_eq!(
            run("qty * price * (1 - discount / 100)", &[("qty", 3.0), ("price", 200.0), ("discount", 10.0)]),
            Some(540.0)
        );
    }

    #[test]
    fn functions() {
        assert_eq!(run("round(2.345, 2)", &[]), Some(2.35));
        assert_eq!(run("round(-2.5)", &[]), Some(-3.0));
        assert_eq!(run("min(4, a, 9)", &[("a", 2.0)]), Some(2.0));
        assert_eq!(run("max(4, a, 9)", &[("a", 2.0)]), Some(9.0));
        assert_eq!(run("abs(a)", &[("a", -7.5)]), Some(7.5));
        let e = parse("days(start, end)").unwrap();
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let got = eval(&e, &|k| match k {
            "start" => Some(Input::Date(d("2026-12-01"))),
            "end" => Some(Input::Date(d("2027-01-05"))),
            _ => None,
        });
        assert_eq!(got, Some(35.0));
    }

    #[test]
    fn missing_values_and_division_by_zero_are_empty() {
        assert_eq!(run("a + 1", &[]), None);
        assert_eq!(run("1 / 0", &[]), None);
        assert_eq!(run("a / b", &[("a", 1.0), ("b", 0.0)]), None);
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["", "1 +", "(1", "1)", "foo(1)", "round()", "days(1, 2)", "a $ b", "1 2", "min()", "A + 1"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40));
        assert!(parse(&deep).is_err());
        assert!(parse(&"1+".repeat(300)).is_err());
    }

    #[test]
    fn lists_references() {
        let (nums, dates) = references(&parse("round(qty * price) + days(start, end)").unwrap());
        assert_eq!(nums, vec!["qty", "price"]);
        assert_eq!(dates, vec!["start", "end"]);
    }
}
