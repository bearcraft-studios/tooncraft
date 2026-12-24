//! Texts plugins hand an app to put in its interface's language: a text is either its words as they
//! are, or `@procraft:i18n:[SOURCE,[VALUES]]`, the source sentence with `{0}`, `{1}` and on standing
//! for the values, each a text of its own, `{ "message" }` (a text the app would translate) or
//! `{ "messages" }` (a list of them). The marker is the same in every Craft app's plugins.
//! ToonCraft's interface is in English, the language the sources are in, so here they are put
//! together as they stand.

use serde_json::Value;

const MARKED: &str = "@procraft:i18n:";
/// The most characters of a source or a value, and the most messages of a list.
const MOST_CHARS: usize = 400;
const MOST_LISTED: usize = 16;

/// `text` as the person reads it. Empty if it is marked and doesn't hold up.
pub(crate) fn plain(text: &str) -> String {
    let Some(json) = text.strip_prefix(MARKED) else { return text.to_owned() };
    let Ok((source, values)) = serde_json::from_str::<(String, Vec<Value>)>(json) else { return String::new() };
    if source.chars().count() > MOST_CHARS {
        return String::new();
    }
    let mut out = String::new();
    let mut rest = source.as_str();
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let value = after.split_once('}').and_then(|(name, on)| {
            let value = values.get(name.parse::<usize>().ok()?)?;
            Some((value_words(value)?, on))
        });
        match value {
            Some((words, on)) => {
                out.push_str(&words);
                rest = on;
            }
            // (a brace of the sentence's own)
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn value_words(value: &Value) -> Option<String> {
    let cut = |s: &str| s.chars().take(MOST_CHARS).collect::<String>();
    if let Some(text) = value.as_str().or_else(|| value.get("message")?.as_str()) {
        return Some(cut(text));
    }
    let listed = value.get("messages")?.as_array()?;
    Some(listed.iter().filter_map(Value::as_str).take(MOST_LISTED).map(cut).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marked_text_is_put_together_and_any_other_stays_as_it_is() {
        assert_eq!(plain("Plain {0} words."), "Plain {0} words.");
        let marked = r#"@procraft:i18n:["{0}: not here: {1}. See {2}.",["Paws {1}",{"messages":["Texture","Blur shape"]},{"message":"Pictures"}]]"#;
        // (a value's own braces are its own)
        assert_eq!(plain(marked), "Paws {1}: not here: Texture, Blur shape. See Pictures.");
        // a place with no value, and a brace alone, stay
        assert_eq!(plain(r#"@procraft:i18n:["{0} {7} {",["a"]]"#), "a {7} {");
        // one that doesn't hold up says nothing, not its marks
        for bad in ["@procraft:i18n:", "@procraft:i18n:[1]", "@procraft:i18n:[\"a\""] {
            assert_eq!(plain(bad), "", "{bad}");
        }
    }
}
