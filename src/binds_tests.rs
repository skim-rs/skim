use super::*;
use actions::Action::*;
#[test]
fn test_parse_action_chain() {
    let parsed = parse_action_chain(
        "execute-silent:1 {}+execute-silent:2 {+}+execute-silent:3 {+n}+reload+if-query-empty:reload+up",
    );
    assert!(parsed.is_ok());
    let res = parsed.unwrap();
    assert_eq!(
        res,
        vec![
            ExecuteSilent("1 {}".into()),
            ExecuteSilent("2 {+}".into()),
            ExecuteSilent("3 {+n}".into()),
            Reload(None),
            IfQueryEmpty("reload".into(), Some("up".into())),
        ]
    );
}
#[test]
fn action_chain_keeps_placeholders() {
    for cmd in [
        "cp {+} {+n}",
        "echo {+:,}",
        "echo {+1:+} {+:)}",
        "echo {1,3} {*:,} {q:1,2}",
    ] {
        let keymap = KeyMap::from(format!("ctrl-a:execute:{cmd}+up,ctrl-b:down").as_str());
        assert_eq!(keymap[&parse_key("ctrl-a").unwrap()], vec![Execute(cmd.into()), Up(1)]);
        assert_eq!(keymap[&parse_key("ctrl-b").unwrap()], vec![Down(1)]);
    }
    assert_eq!(
        parse_action_chain("if-query-empty:execute:cp {+} {+n}+up+down").unwrap(),
        vec![IfQueryEmpty("execute:cp {+} {+n}".into(), Some("up".into())), Down(1)]
    );
}
#[test]
fn unclosed_placeholders_do_not_hide_separators() {
    let keymap = KeyMap::from("ctrl-a:execute(echo {+),ctrl-b:execute(echo {})");
    assert_eq!(keymap[&parse_key("ctrl-a").unwrap()], vec![Execute("echo {+".into())]);
    assert_eq!(keymap[&parse_key("ctrl-b").unwrap()], vec![Execute("echo {}".into())]);
    for cmd in ["printf '{+literal'", "echo {+zz}"] {
        assert_eq!(
            parse_action_chain(&format!("execute:{cmd}+up")).unwrap(),
            vec![Execute(cmd.into()), Up(1)]
        );
    }
}
/// Checks a chain of one or two actions, alone and as the branches of a condition.
fn assert_chain(first: &str, second: Option<&str>) {
    let chain = second.map_or(first.to_string(), |second| format!("{first}+{second}"));
    let expected: Vec<_> = [Some(first), second]
        .into_iter()
        .flatten()
        .map(|action| actions::parse_action(action).unwrap())
        .collect();
    assert_eq!(parse_action_chain(&chain).unwrap(), expected, "{chain}");
    assert_eq!(
        parse_action_chain(&format!("if-query-empty:{chain}")).unwrap(),
        vec![IfQueryEmpty(first.into(), second.map(String::from))],
        "{chain}"
    );
}
#[test]
fn action_chain_ignores_quoted_separators() {
    for (first, second) in [
        (r#"execute:echo "(""#, Some("up")),
        (r#"execute:echo "(" {+}"#, Some("up")),
        (r#"execute:echo "(x)""#, Some("up")),
        (r#"execute:echo "a+b""#, Some("up")),
        (r#"reload:echo "a+b""#, Some("up")),
        (r#"execute:echo "a(b+c)""#, None),
        (r#"execute:echo "(""#, Some(r#"execute:echo ")""#)),
        (r#"execute:echo ""#, Some("up")),
        // Apostrophes are not always quotes
        ("execute(it's)", Some("execute(isn't)")),
        ("reload(a+b)", None),
        // Only commands have quotes
        ("set-query(\")", Some("set-query(\")")),
        ("set-header:'", Some("set-header:'")),
        ("add-char:\"", Some("add-char:\"")),
        ("add-char(')", Some("add-char(')")),
        ("add-char:(", Some("add-char())")),
    ] {
        assert_chain(first, second);
    }
}
#[cfg(not(windows))]
#[test]
fn action_chain_parses_commands_like_sh() {
    for (first, second) in [
        ("execute:printf '('", Some("execute:printf ')'")),
        ("execute:printf 'a+b'", Some("up")),
        ("execute:echo '", Some("up")),
        (r#"execute:printf \""#, Some(r#"execute:printf \""#)),
        (r#"execute:printf "\"+""#, None),
        (r#"execute:printf "\\""#, Some("up")),
        (r"execute:printf '\'", Some("up")),
        (r"execute:printf \(", Some("up")),
        (r"execute:printf \)", Some("up")),
        // A backslash escapes the separator itself, as in sh
        (r"execute:printf \+", Some("up")),
        (r"execute:grep \+ file", Some("up")),
        (r"execute(printf \(\) a+b)", Some("up")),
        // Quotes and escapes in a group are not parsed: they can be nested or in a comment
        (r"execute(echo '\(' ')' a+b)", Some("up")),
        (r#"execute(echo ok # ")"#, Some(r#"execute(echo "two")"#)),
        (r#"execute(echo "$(printf ")+(")")"#, Some("up")),
        (r#"execute:echo ok # ""#, Some(r#"execute:echo "two""#)),
        ("execute:echo '( #' 'a+b)'", Some("up")),
        ("execute:echo a#'b+c'", Some("up")),
        ("execute:printf '(';\t# it's\nprintf 'a+b)'", Some("up")),
    ] {
        assert_chain(first, second);
    }
}
/// CMD only has double quotes, and the backslash is a path separator.
#[cfg(windows)]
#[test]
fn action_chain_parses_commands_like_cmd() {
    for (first, second) in [
        (r"execute(dir C:\)", Some("up")),
        (r"execute(echo C:\(x)+y)", Some("up")),
        (r"execute:echo C:\(x)", Some("up")),
        (r#"execute(dir "C:\")"#, Some(r#"execute(echo "x")"#)),
        (r#"execute:dir C:\"a+b""#, Some("up")),
        ("execute(echo ')", Some("execute(echo ')")),
    ] {
        assert_chain(first, second);
    }
}
#[test]
fn add_char_in_another_argument_is_not_an_action() {
    for query in ["add-char:(x)+y", "a+add-char:(x)+y", "if-x:add-char:(x)+y"] {
        assert_eq!(
            parse_action_chain(&format!("set-query({query})+up")).unwrap(),
            vec![SetQuery(query.into()), Up(1)]
        );
    }
    let cmd = r#"echo add-char:"a+b""#;
    assert_eq!(
        parse_action_chain(&format!("execute:{cmd}+up")).unwrap(),
        vec![Execute(cmd.into()), Up(1)]
    );
}
#[test]
fn add_char_accepts_quotes_and_parentheses() {
    assert_eq!(
        parse_action_chain("add-char:\"+add-char(')+add-char(()+add-char())+add-char:)").unwrap(),
        ['"', '\'', '(', ')', ')'].map(AddChar)
    );
}
#[test]
fn documented_key_names_parse() {
    for (name, code) in [
        ("del", KeyCode::Delete),
        ("pgdn", KeyCode::PageDown),
        ("é", KeyCode::Char('é')),
    ] {
        assert_eq!(parse_key(name).unwrap(), KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn shifted_unicode_keys_match_uppercase_bindings() {
    for (lower, upper) in [('ä', 'Ä'), ('é', 'É'), ('λ', 'Λ')] {
        for prefix in ["", "alt-", "ctrl-"] {
            assert_eq!(
                parse_key(&format!("{prefix}shift-{lower}")).unwrap(),
                parse_key(&format!("{prefix}{upper}")).unwrap()
            );
        }
    }
    assert!(parse_key("shift-ß").is_err());
}

#[test]
fn test_parse_key() {
    assert_eq!(
        parse_key("a").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::empty())
    );

    assert_eq!(
        parse_key("A").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::SHIFT)
    );

    assert_eq!(
        parse_key("alt-a").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)
    );

    assert_eq!(
        parse_key("alt-A").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT | KeyModifiers::SHIFT)
    );
    assert_eq!(
        parse_key("alt-shift-a").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT | KeyModifiers::SHIFT)
    );

    assert_eq!(
        parse_key("ctrl-a").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)
    );

    assert_eq!(
        parse_key("ctrl-A").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL | KeyModifiers::SHIFT)
    );
    assert_eq!(
        parse_key("ctrl-shift-a").unwrap(),
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL | KeyModifiers::SHIFT)
    );

    assert_eq!(
        parse_key("f10").unwrap(),
        KeyEvent::new(KeyCode::F(10), KeyModifiers::empty())
    );

    assert_eq!(
        parse_key("space").unwrap(),
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("enter").unwrap(),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("bspace").unwrap(),
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("bs").unwrap(),
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("up").unwrap(),
        KeyEvent::new(KeyCode::Up, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("down").unwrap(),
        KeyEvent::new(KeyCode::Down, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("left").unwrap(),
        KeyEvent::new(KeyCode::Left, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("right").unwrap(),
        KeyEvent::new(KeyCode::Right, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("tab").unwrap(),
        KeyEvent::new(KeyCode::Tab, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("btab").unwrap(),
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("esc").unwrap(),
        KeyEvent::new(KeyCode::Esc, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("home").unwrap(),
        KeyEvent::new(KeyCode::Home, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("end").unwrap(),
        KeyEvent::new(KeyCode::End, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("pgup").unwrap(),
        KeyEvent::new(KeyCode::PageUp, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("pgdown").unwrap(),
        KeyEvent::new(KeyCode::PageDown, KeyModifiers::empty())
    );
    assert_eq!(
        parse_key("change").unwrap(),
        KeyEvent::new(KeyCode::F(255), KeyModifiers::empty())
    );
}

#[test]
fn skim_event_name_roundtrip() {
    // Named events resolve to distinct reserved key events and back.
    for (name, event) in [
        ("start", SkimEvent::Start),
        ("load", SkimEvent::Load),
        ("change", SkimEvent::Change),
        ("result", SkimEvent::Result),
        ("focus", SkimEvent::Focus),
        ("zero", SkimEvent::Zero),
        ("one", SkimEvent::One),
        ("double-click", SkimEvent::DoubleClick),
    ] {
        assert_eq!(SkimEvent::from_name(name), Some(event));
        assert_eq!(parse_key(name).unwrap(), KeyEvent::from(event));
    }
    // Unknown names are not events.
    assert_eq!(SkimEvent::from_name("nope"), None);
    // A binding referencing an event name resolves to an action chain.
    let keymap = KeyMap::from("start:first,load:last,change:first,double-click:accept");
    for event in [
        SkimEvent::Start,
        SkimEvent::Load,
        SkimEvent::Change,
        SkimEvent::DoubleClick,
    ] {
        assert!(keymap.get(&event.key_event()).is_some());
    }
}

#[test]
fn key_name_formats_fzf_style() {
    // Canonical names round-trip through `parse_key`.
    for name in [
        "a",
        "A",
        "1",
        "ctrl-a",
        "alt-b",
        "ctrl-alt-c",
        "ctrl-space",
        "space",
        "alt-enter",
        "shift-tab",
        "esc",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "f10",
    ] {
        let key = parse_key(name).unwrap();
        assert_eq!(key_name(&key), name, "{name}");
    }
    // Keys that `parse_key` only knows by an alias still get the canonical name.
    assert_eq!(key_name(&parse_key("pgup").unwrap()), "page-up");
    assert_eq!(key_name(&parse_key("bspace").unwrap()), "backspace");
    assert_eq!(key_name(&parse_key("alt-bspace").unwrap()), "alt-backspace");
    // A shift on a non-character key keeps the prefix.
    assert_eq!(key_name(&KeyEvent::new(KeyCode::Tab, KeyModifiers::SHIFT)), "shift-tab");
    assert_eq!(
        key_name(&KeyEvent::new(KeyCode::BackTab, KeyModifiers::all())),
        "shift-tab"
    );
    // Synthetic events report their event name.
    for event in [
        SkimEvent::Start,
        SkimEvent::Load,
        SkimEvent::Change,
        SkimEvent::Result,
        SkimEvent::Focus,
        SkimEvent::Zero,
        SkimEvent::One,
        SkimEvent::DoubleClick,
    ] {
        assert_eq!(key_name(&event.key_event()), event.name());
    }
}

#[test]
fn double_click_accepts_by_default() {
    assert_eq!(
        get_default_key_map().get(&SkimEvent::DoubleClick.key_event()),
        Some(&vec![Accept(None)])
    );
}

#[test]
fn parse_key_error_cases() {
    // Empty input.
    assert!(parse_key("").is_err());
    // Unknown modifier.
    assert!(parse_key("hyper-a").is_err());
    // Unknown key name.
    assert!(parse_key("notakey").is_err());
    // Invalid function-key index.
    assert!(parse_key("fXY").is_err());
}

#[test]
fn keymap_from_str_parses_bindings() {
    let keymap = KeyMap::from("ctrl-a:abort,enter:accept");
    // Both keys resolve to action chains.
    assert!(keymap.get(&parse_key("ctrl-a").unwrap()).is_some());
    assert!(keymap.get(&parse_key("enter").unwrap()).is_some());
}

#[test]
fn keymap_from_str_preserves_nested_bind_separators() {
    let keymap = KeyMap::from("ctrl-z:bind(ctrl-x:abort+up),ctrl-w:unbind(ctrl-x,ctrl-y)");

    assert_eq!(
        keymap.get(&parse_key("ctrl-z").unwrap()),
        Some(&vec![Bind("ctrl-x:abort+up".into())])
    );
    assert_eq!(
        keymap.get(&parse_key("ctrl-w").unwrap()),
        Some(&vec![Unbind("ctrl-x,ctrl-y".into())])
    );
}

#[test]
fn parse_action_chain_preserves_nested_bind_chain() {
    assert_eq!(
        parse_action_chain("bind(ctrl-x:abort+up)").unwrap(),
        vec![Bind("ctrl-x:abort+up".into())]
    );
}

#[test]
fn parse_keymaps_collects_iterator() {
    let keymap = parse_keymaps(["ctrl-x:abort", "up:up"].into_iter());
    assert!(keymap.get(&parse_key("ctrl-x").unwrap()).is_some());
}

#[test]
fn action_binds_key_wins_over_action() {
    // A bare action name that is not a key binds the action as a follow-up.
    let binds = parse_action_binds(["first:last"].into_iter());
    assert_eq!(binds.get("first"), Some(&vec![Last]));

    // A name that is also a real key (`up`) is left to the key map, so it is
    // NOT registered as an action trigger.
    let binds = parse_action_binds(["up:down"].into_iter());
    assert!(!binds.contains_key("up"));

    // `act-` forces the action interpretation even for a key-shaped name.
    let binds = parse_action_binds(["act-up:down"].into_iter());
    assert_eq!(binds.get("up"), Some(&vec![Down(1)]));

    // Actions that require arguments when executed are still valid triggers.
    let binds = parse_action_binds(
        [
            "act-add-char:last",
            "act-execute:last",
            "act-execute-silent:last",
            "act-set-preview-cmd:last",
            "act-set-query:last",
        ]
        .into_iter(),
    );
    for name in ["add-char", "execute", "execute-silent", "set-preview-cmd", "set-query"] {
        assert_eq!(binds.get(name), Some(&vec![Last]), "missing trigger `{name}`");
    }
}

#[test]
fn action_binds_parse_suppress_chain() {
    // `suppress` is parsed like any other action and kept in the chain.
    let binds = parse_action_binds(["act-up:suppress+down"].into_iter());
    assert_eq!(binds.get("up"), Some(&vec![Suppress, Down(1)]));
}

#[test]
fn action_trigger_name_resolves_actions() {
    // `act-` targets the action explicitly; a bare action name works too.
    assert_eq!(action_trigger_name("act-up"), Some("up"));
    assert_eq!(action_trigger_name("first"), Some("first"));
    // Argument-taking actions resolve by name alone.
    assert_eq!(action_trigger_name("act-execute"), Some("execute"));
    // Unknown names are not triggers.
    assert_eq!(action_trigger_name("nope"), None);
    assert_eq!(action_trigger_name("act-nope"), None);
}

#[test]
fn action_binds_invalid_specs_are_skipped() {
    // An unknown trigger and an invalid chain are both dropped (with a debug
    // log) without affecting valid binds in the same list.
    let binds = parse_action_binds(["nokey:last", "act-up:not-an-action", "first:last"].into_iter());
    assert_eq!(binds.len(), 1);
    assert_eq!(binds.get("first"), Some(&vec![Last]));
}

#[test]
fn action_binds_split_top_level_preserves_commas_in_args() {
    // A single `--bind` spec containing a comma inside `(...)` must not be split
    // there: `options.rs` uses `split_top_level(part, ',')` so the comma stays
    // part of the action argument instead of garbling the follow-up binding.
    let spec = "act-up:execute(echo a,b),first:last";
    let binds = parse_action_binds(split_top_level(spec, ',').into_iter());
    assert_eq!(binds.get("up"), Some(&vec![Execute(String::from("echo a,b"))]));
    assert_eq!(binds.get("first"), Some(&vec![Last]));
}

#[test]
fn parse_action_chain_unknown_is_error() {
    assert!(parse_action_chain("not-a-real-action").is_err());
}

#[test]
fn parse_action_chain_accept_execute_reload_with_args() {
    // `accept:hello`, `execute(...)` and `reload(...)` parse to the expected actions.
    assert_eq!(
        parse_action_chain("accept:hello").unwrap(),
        vec![Accept(Some("hello".into()))]
    );
    assert_eq!(
        parse_action_chain("execute(echo foo)").unwrap(),
        vec![Execute("echo foo".into())]
    );
    assert_eq!(
        parse_action_chain("reload(echo hello)").unwrap(),
        vec![Reload(Some("echo hello".into()))]
    );
    assert_eq!(parse_action_chain("reload").unwrap(), vec![Reload(None)]);
}
