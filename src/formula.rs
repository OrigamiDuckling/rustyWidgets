//! Bounded precedence parser for Rainmeter numeric expressions.
pub fn eval(s: &str, lookup: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    if s.len() > 1024 {
        return None;
    }
    let mut p = Parser {
        rest: s.trim(),
        lookup: &lookup,
    };
    let n = p.expr(0, 0)?;
    (p.rest.trim().is_empty() && n.is_finite()).then_some(n)
}
struct Parser<'a> {
    rest: &'a str,
    lookup: &'a dyn Fn(&str) -> Option<f64>,
}
impl Parser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(r) = self.rest.strip_prefix(token) {
            self.rest = r;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<f64> {
        if depth > 40 {
            return None;
        }
        let d = depth + 1;
        let mut a = if self.eat("(") {
            let n = self.expr(0, d)?;
            if !self.eat(")") {
                return None;
            }
            n
        } else if self.eat("-") {
            -self.expr(12, d)?
        } else if self.eat("+") {
            self.expr(12, d)?
        } else if self.eat("~") {
            (!(self.expr(12, d)? as i64)) as f64
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            let end = self
                .rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(self.rest.len());
            let mut n = self.rest[..end].parse::<f64>().ok()?;
            self.rest = &self.rest[end..];
            if self.rest.starts_with(['e', 'E']) {
                self.rest = &self.rest[1..];
                let sign = if self.eat("-") {
                    -1
                } else {
                    self.eat("+");
                    1
                };
                let end = self
                    .rest
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(self.rest.len());
                n *= 10f64.powi(sign * self.rest[..end].parse::<i32>().ok()?);
                self.rest = &self.rest[end..];
            }
            n
        } else {
            let end = self
                .rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(self.rest.len());
            if end == 0 {
                return None;
            }
            let id = self.rest[..end].to_lowercase();
            self.rest = &self.rest[end..];
            if self.eat("(") {
                let mut args = vec![self.expr(0, d)?];
                while self.eat(",") {
                    args.push(self.expr(0, d)?)
                }
                if !self.eat(")") {
                    return None;
                }
                let v = args[0];
                match (id.as_str(), args.as_slice()) {
                    ("max", _) => args.into_iter().reduce(f64::max)?,
                    ("min", _) => args.into_iter().reduce(f64::min)?,
                    ("round", [x, y]) => {
                        let base = 10f64.powi((*y as i32).clamp(-15, 15));
                        (x * base).round() / base
                    }
                    ("clamp", [x, lo, hi]) if lo <= hi => x.clamp(*lo, *hi),
                    ("atan2", [y, x]) => y.atan2(*x),
                    (_, [_]) => match id.as_str() {
                        "abs" => v.abs(),
                        "sin" => v.sin(),
                        "cos" => v.cos(),
                        "tan" => v.tan(),
                        "asin" => v.asin(),
                        "acos" => v.acos(),
                        "atan" => v.atan(),
                        "exp" => v.exp(),
                        "ln" => v.ln(),
                        "log" => v.log10(),
                        "sqrt" => v.sqrt(),
                        "frac" => v.fract(),
                        "trunc" => v.trunc(),
                        "floor" => v.floor(),
                        "ceil" => v.ceil(),
                        "round" => v.round(),
                        "rad" => v.to_radians(),
                        "deg" => v.to_degrees(),
                        "sgn" => {
                            if v == 0. {
                                0.
                            } else {
                                v.signum()
                            }
                        }
                        "neg" => -v,
                        _ => return None,
                    },
                    _ => return None,
                }
            } else {
                match id.as_str() {
                    "pi" => std::f64::consts::PI,
                    "e" => std::f64::consts::E,
                    _ => (self.lookup)(&id)?,
                }
            }
        };
        loop {
            self.rest = self.rest.trim_start();
            if min == 0 && self.eat("?") {
                let yes = self.expr(0, d)?;
                if !self.eat(":") {
                    return None;
                }
                let no = self.expr(0, d)?;
                a = if a != 0. { yes } else { no };
                continue;
            }
            let Some((op, prec)) = [
                ("||", 1),
                ("&&", 2),
                ("**", 11),
                (">>", 8),
                ("<<", 8),
                (">=", 7),
                ("<=", 7),
                ("<>", 6),
                ("!=", 6),
                ("==", 6),
                ("=", 6),
                ("<", 7),
                (">", 7),
                ("|", 3),
                ("^", 4),
                ("&", 5),
                ("+", 9),
                ("-", 9),
                ("*", 10),
                ("/", 10),
                ("%", 10),
            ]
            .into_iter()
            .find(|(t, _)| self.rest.starts_with(t)) else {
                break;
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[op.len()..];
            let b = self.expr(prec + u8::from(op != "**"), d)?;
            let (u, v) = (a as i64, b as i64);
            let flag = |x: bool| u8::from(x) as f64;
            a = match op {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" => a / b,
                "%" => a % b,
                "**" => a.powf(b),
                "=" | "==" => flag(a == b),
                "!=" | "<>" => flag(a != b),
                "<" => flag(a < b),
                ">" => flag(a > b),
                ">=" => flag(a >= b),
                "<=" => flag(a <= b),
                "||" => flag(a != 0. || b != 0.),
                "&&" => flag(a != 0. && b != 0.),
                "|" => (u | v) as f64,
                "^" => (u ^ v) as f64,
                "&" => (u & v) as f64,
                "<<" => u.checked_shl(v.try_into().ok()?)? as f64,
                ">>" => u.checked_shr(v.try_into().ok()?)? as f64,
                _ => return None,
            };
        }
        Some(a)
    }
}
#[test]
fn rainmeter_math() {
    for (s, n) in [
        ("2**3 + 5^1", 12.),
        ("1<2 ? Clamp(TEST, 0, 50) : 0", 50.),
        ("round(4.516, 2)", 4.52),
        ("5 % 3 + -3", -1.),
        ("2<>3 && cos(0)=1", 1.),
    ] {
        assert_eq!(eval(s, |id| (id == "test").then_some(70.)), Some(n), "{s}")
    }
    for bad in ["(", "(5+3", "42hello", "1/0", "1<<70", "clamp(2,5,0)"] {
        assert!(eval(bad, |_| None).is_none())
    }
}
