//! `name.modifier:value`: which values of an attribute a term selects.

use crate::date;
use crate::error::{Result, fail};
use crate::modification;

use super::pattern::Pattern;
use super::{DateTest, Expr, Field, Order, Parser, Test, not, unquote};

/// The attributes that hold a date.
const DATES: [&str; 8] = [
    "due",
    "scheduled",
    "wait",
    "until",
    "entry",
    "modified",
    "end",
    "start",
];

impl Parser<'_> {
    pub(super) fn attribute(&mut self, written: &str, modifier: &str, raw: &str) -> Result<Expr> {
        let shown = format!(
            "'{written}{}{modifier}:{raw}'",
            if modifier.is_empty() { "" } else { "." }
        );
        let found = modification::attribute_name(written, self.config).unwrap_or(written);
        let field = match found {
            "project" => Some(Field::Project),
            "status" => Some(Field::Status),
            "priority" => Some(Field::Priority),
            "description" => Some(Field::Description),
            "tags" => Some(Field::Tags),
            _ => None,
        };
        let date = DATES.into_iter().find(|&name| name == found);
        if field.is_none() && date.is_none() {
            return fail(format!("{shown}: no filter by '{found}' is supported."));
        }

        let quoted = raw.starts_with(['"', '\'']);
        if raw == "\"" || raw == "'" {
            return fail(format!("{shown}: a quote on its own is not supported."));
        }
        let value = unquote(raw);
        self.seen.word(raw);
        let unsupported = || {
            fail(format!(
                "{shown}: the modifier '{modifier}' is not supported for '{found}'."
            ))
        };
        let order = match modifier {
            "before" => Some(Order::Before),
            "after" => Some(Order::After),
            "by" => Some(Order::By),
            _ => None,
        };
        if matches!(modifier, "any" | "none") && !value.is_empty() {
            return fail(format!("{shown}: '{modifier}' takes no value."));
        }
        // Without `rc.regex`, the official program reads outside the text for some of these.
        let searches = matches!(modifier, "has" | "contains" | "hasnt");
        if value.is_empty()
            && (order.is_some()
                || matches!(modifier, "startswith" | "endswith")
                || searches && !self.config.regex())
        {
            return fail(format!("{shown}: '{modifier}' needs a value."));
        }
        if modifier == "endswith" && !self.config.regex() {
            return fail(format!(
                "{shown}: with rc.regex off, the official program selects other Tasks too. 'endswith' needs rc.regex on."
            ));
        }

        if let Some(name) = date {
            let time = if value.is_empty() {
                None
            } else {
                // The official program knows the names in lower case only.
                let named = value.bytes().all(|c| c.is_ascii_alphabetic());
                let time = date::parse(value, self.now)
                    .filter(|_| !named || value.bytes().all(|c| c.is_ascii_lowercase()));
                let Some(time) = time else {
                    return fail(format!("{shown}: '{value}' is not a supported date."));
                };
                Some(time)
            };
            let test = |test| Expr::Date(name, test);
            return Ok(match (modifier, order, time) {
                ("", _, _) => test(DateTest::Day(time)),
                ("not", _, _) => not(test(DateTest::Day(time))),
                ("is" | "equals", _, _) => test(DateTest::Is(time)),
                ("none", _, _) => test(DateTest::Is(None)),
                ("any", _, _) => not(test(DateTest::Is(None))),
                (_, Some(order), Some(time)) => test(DateTest::Order(order, time)),
                _ => return unsupported(),
            });
        }

        let Some(field) = field else {
            return unsupported();
        };
        self.seen.status |= field == Field::Status;
        if !quoted && modification::is_reference(value, self.config) {
            let problem = format!(
                "{shown}: the official program takes '{value}' for the attribute of that name. Quote it, such as {written}:'{value}' with the quotes inside the argument, to search for the word."
            );
            // A program that searches descriptions passes any text, and reading is harmless.
            if field != Field::Description {
                return fail(problem);
            }
            self.doubt = Some(problem);
        }
        let test = |test| Expr::Text(field, test);
        let matching = |pattern: String| -> Result<Expr> {
            Ok(test(Test::Match(Pattern::new(&pattern, self.config)?)))
        };
        Ok(match modifier {
            "" => test(Test::Starts(value.into())),
            "not" => not(test(Test::Starts(value.into()))),
            "is" | "equals" => test(Test::Is(value.into())),
            "none" => test(Test::Is(String::new())),
            "any" => not(test(Test::Is(String::new()))),
            "has" | "contains" => matching(value.into())?,
            "hasnt" => not(matching(value.into())?),
            "startswith" | "endswith" if quoted => {
                return fail(format!(
                    "{shown}: '{modifier}' takes a value without quotes."
                ));
            }
            "startswith" => matching(format!("^{value}"))?,
            "endswith" => matching(format!("{value}$"))?,
            _ => {
                let Some(order) = order else {
                    return unsupported();
                };
                if matches!(field, Field::Status | Field::Tags) {
                    return unsupported();
                }
                if field == Field::Priority
                    && (!["H", "M", "L"].contains(&value)
                        || self.config.text("uda.priority.values") != "H,M,L,")
                {
                    return fail(format!("{shown}: only H, M and L have an order."));
                }
                test(Test::Order(order, value.into()))
            }
        })
    }
}
