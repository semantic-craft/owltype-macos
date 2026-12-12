const PREFIX: &str = "$";
const NAME: &str = "name";
const MAX_DEPTH: usize = 32;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "action", content = "token", rename_all = "snake_case")]
pub(super) enum Step {
    Literal(String),
    Backspace,
    Resume,
}

pub(super) fn advance(token: &str, key: u32) -> Step {
    let key = match key {
        0xff08 if !token.is_empty() => return Step::Backspace,
        0xffb0..=0xffb9 => b'0' + (key - 0xffb0) as u8,
        0xffae => b'.',
        0x20..=0x7e => key as u8,
        _ => return Step::Resume,
    };
    match token {
        "" if key == b'$' => Step::Literal(PREFIX.into()),
        "" => Step::Resume,
        PREFIX | NAME => match key {
            b'(' if token == PREFIX => Step::Literal(")".into()),
            b'{' if token == PREFIX => Step::Literal("}".into()),
            b'?' | b'#' | b'!' | b'@' | b'*' if token == PREFIX => Step::Literal(String::new()),
            b'$' => Step::Literal(PREFIX.into()),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'/' | b'~' => {
                Step::Literal(NAME.into())
            }
            _ => Step::Resume,
        },
        stack => expression(stack, key),
    }
}

fn expression(token: &str, key: u8) -> Step {
    if token.len() > MAX_DEPTH
        || !token.starts_with([')', '}'])
        || !token
            .bytes()
            .all(|byte| matches!(byte, b')' | b'}' | b'\\' | b'\'' | b'"' | b'`'))
    {
        return Step::Resume;
    }
    let mut stack = token.to_owned();
    match token.as_bytes().last().copied() {
        Some(top) if top == b'\\' || top == key => {
            stack.pop();
        }
        Some(b'\'') => {}
        _ if key == b'\\' => stack.push('\\'),
        Some(b'"' | b'`') => {}
        _ => match key {
            b'(' => stack.push(')'),
            b'{' => stack.push('}'),
            b'\'' | b'"' | b'`' => stack.push(char::from(key)),
            _ => {}
        },
    }
    if stack.len() > MAX_DEPTH {
        stack.clear();
    }
    Step::Literal(stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn literal(input: &str) -> String {
        let mut token = String::new();
        for byte in input.bytes() {
            let Step::Literal(next) = advance(&token, byte.into()) else {
                panic!("unexpected boundary at {byte} in {input}");
            };
            token = next;
        }
        token
    }

    #[test]
    fn variable_names_and_prices_leave_the_boundary_for_chinese_input() {
        for input in [
            "$",
            "$$name",
            "$demo-task",
            "$2",
            "$29.90",
            "$HOME/bin",
            "$foo_bar",
        ] {
            let token = literal(input);
            for boundary in [b',' as u32, b' ' as u32, 0xff09, 0xff0d, 0xff51, 0xff1b] {
                assert_eq!(advance(&token, boundary), Step::Resume);
            }
            assert_eq!(advance(&token, 0xff08), Step::Backspace);
        }
    }

    #[test]
    fn explicit_ends_release_the_next_letter() {
        for input in [
            "$$(pwd)",
            "$?",
            "${HOME}",
            "$(echo $(pwd))",
            r#"$(echo ")" 'a,b' \))"#,
            r#"${a:-$(echo "}" \" )}"#,
        ] {
            assert_eq!(advance(&literal(input), 'j' as u32), Step::Resume);
        }
    }

    #[test]
    fn editing_and_keypad_do_not_become_candidate_selection() {
        let Step::Literal(token) = advance(&literal("$"), 0xffb2) else {
            panic!("a keypad digit must stay literal");
        };
        let Step::Literal(price) = advance(&token, 0xffae) else {
            panic!("a keypad decimal must stay literal");
        };
        assert_eq!(advance(&price, 0xff08), Step::Backspace);
        assert_eq!(advance("", 0xff08), Step::Resume);
        assert_eq!(advance("", b'%' as u32), Step::Resume);
    }

    #[test]
    fn nesting_is_bounded() {
        let input = format!("${}", "(".repeat(MAX_DEPTH + 1));
        assert_eq!(advance(&literal(&input), 'j' as u32), Step::Resume);
    }
}
