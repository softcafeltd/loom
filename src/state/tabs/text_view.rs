use crate::consts::{VIEWER_PAGE_BYTES, VIEWER_PAGE_LINES};
use crate::domain::request::BodyType;
use iced_code_editor::CodeEditor;

/// Returns `true` when a code-editor message changes buffer content (insert,
/// delete, paste, undo/redo, etc.). Navigation, scrolling, focus, selection
/// and search messages do NOT count — they shouldn't mark the request as
/// modified.
pub(crate) fn editor_message_edits_content(message: &iced_code_editor::Message) -> bool {
    use iced_code_editor::Message as EditorMessage;

    matches!(
        message,
        EditorMessage::CharacterInput(_)
            | EditorMessage::Backspace
            | EditorMessage::Delete
            | EditorMessage::Enter
            | EditorMessage::Tab
            | EditorMessage::Paste(_)
            | EditorMessage::Cut
            | EditorMessage::DeleteSelection
            | EditorMessage::Undo
            | EditorMessage::Redo
            | EditorMessage::MoveLineUp
            | EditorMessage::MoveLineDown
            | EditorMessage::ToggleComment
            | EditorMessage::DuplicateLineDown
            | EditorMessage::DuplicateLineUp
            | EditorMessage::ReplaceNext
            | EditorMessage::ReplaceAll
            | EditorMessage::ImeCommit(_)
    )
}

/// Byte offsets where each viewer page starts (first is always 0), so the
/// editor can show any slice of a large body without holding it all.
///
/// Each page covers at most `VIEWER_PAGE_BYTES` bytes *and* at most
/// `VIEWER_PAGE_LINES` lines — whichever binds first — so both freeze
/// vectors (one giant wrapped line, or a flood of tiny lines) stay bounded.
/// Pages tile contiguously: nothing is skipped between them.
///
/// Always cuts on a `char` boundary — slicing a `str` by a byte index that
/// lands inside a multi-byte UTF-8 sequence panics, and with `panic = "abort"`
/// that would take the whole app down on any non-ASCII response.
pub(crate) fn page_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut start = 0;
    while start < text.len() {
        let end = page_end(text, start);
        if end >= text.len() {
            break;
        }
        starts.push(end);
        start = end;
    }
    starts
}

/// End offset of the page starting at `start`: at most `VIEWER_PAGE_BYTES`
/// ahead and at most `VIEWER_PAGE_LINES` newlines in. Always a `char`
/// boundary, always past `start` (when `start` is inside the text).
fn page_end(text: &str, start: usize) -> usize {
    let end = floor_char_boundary(text, (start + VIEWER_PAGE_BYTES).min(text.len()));
    // Newlines are single bytes that can never hide inside a multi-byte
    // sequence, so these byte offsets are always char boundaries — and byte
    // scanning is far cheaper than decoding chars.
    let mut seen = 0usize;
    for (j, &b) in text.as_bytes()[start..end].iter().enumerate() {
        if b == b'\n' {
            seen += 1;
            if seen > VIEWER_PAGE_LINES {
                return start + j;
            }
        }
    }
    end
}

/// Largest `char` boundary in `text` at or below `byte` (`byte` is clamped
/// into range first, so this never panics).
fn floor_char_boundary(text: &str, byte: usize) -> usize {
    let mut candidate = byte.min(text.len());
    while candidate > 0 && !text.is_char_boundary(candidate) {
        candidate -= 1;
    }
    candidate
}

/// Syntax token for a given body type.
pub(crate) fn body_syntax(body_type: &BodyType) -> &'static str {
    match body_type {
        BodyType::Json => "json",
        BodyType::Xml => "xml",
        BodyType::Html => "html",
        BodyType::JavaScript => "js",
        // GraphQL has no syntax in the editor's default set, and its queries
        // are brace-delimited — plain text is the honest answer here.
        _ => "txt",
    }
}

/// Syntax token for a body, preferring what the content actually looks like.
///
/// The declared body type is often out of step with the buffer: a request saved
/// or imported with type `None`/`Text` frequently holds JSON, and until the user
/// happens to flip the picker it would be tokenized as plain text — pasted JSON
/// showing up with no highlighting at all. Sniffing the content means
/// highlighting follows what is really there, while the declared type still
/// decides how the request is *sent*.
pub(crate) fn body_syntax_for(body_type: &BodyType, content: &str) -> &'static str {
    match body_syntax(body_type) {
        "txt" if looks_like_json_body(body_type, content) => "json",
        syntax => syntax,
    }
}

/// Whether content-based JSON detection applies. A GraphQL query is itself
/// brace-delimited (`{ me { id } }`), so sniffing there would tokenize every
/// query as JSON.
pub(crate) fn looks_like_json_body(body_type: &BodyType, content: &str) -> bool {
    !matches!(body_type, BodyType::GraphQL) && has_json_shape(content)
}

/// Cheap structural check for JSON: does the text start with `{`/`[` and end
/// with the matching bracket?
///
/// Deliberately not a full parse — this runs while the user is mid-edit, when
/// the body is usually *invalid* JSON, and it should still be highlighted as
/// JSON. Only the outermost shape is considered.
pub(crate) fn has_json_shape(content: &str) -> bool {
    let trimmed = content.trim();
    matches!(
        (trimmed.as_bytes().first(), trimmed.as_bytes().last()),
        (Some(b'{'), Some(b'}')) | (Some(b'['), Some(b']'))
    )
}

/// Create a themed `CodeEditor` for the given content and syntax.
pub(crate) fn make_code_editor(content: &str, syntax: &str) -> CodeEditor {
    use crate::ui::theme::{MONO, Palette};
    let mut ed = CodeEditor::new(content, syntax);
    ed.set_theme(Palette::code_editor_style());
    ed.set_font(MONO);
    ed.set_font_size(crate::ui::theme::TEXT_MD, true);
    ed.set_line_height(crate::ui::theme::EDITOR_LINE_HEIGHT);
    ed.set_indent_style(iced_code_editor::IndentStyle::Spaces(4));
    ed.set_show_whitespace(false);
    ed.set_fold_markers(iced_code_editor::FoldMarkers::OnGutterHover);
    ed.set_fold_marker_position(iced_code_editor::FoldMarkerPosition::BeforeLineNumbers);
    ed.set_gutter_layout(iced_code_editor::GutterLayout {
        width: crate::ui::theme::GUTTER_WIDTH,
        number_size: crate::ui::theme::GUTTER_NUMBER_SIZE,
        number_right_padding: crate::ui::theme::GUTTER_NUMBER_PADDING,
    });
    ed.set_content_padding(
        crate::ui::theme::EDITOR_PADDING,
        crate::ui::theme::EDITOR_PADDING,
    );
    ed
}

#[cfg(test)]
mod body_syntax_tests {
    use super::*;
    use crate::state::tabs::RequestTabState;

    #[test]
    fn declared_json_always_wins() {
        assert_eq!(body_syntax_for(&BodyType::Json, ""), "json");
        assert_eq!(body_syntax_for(&BodyType::Json, "not json at all"), "json");
    }

    /// The reported bug: JSON pasted into a body whose declared type is not JSON
    /// must still be highlighted as JSON.
    #[test]
    fn json_content_is_detected_regardless_of_declared_type() {
        for body_type in [BodyType::None, BodyType::Text] {
            assert_eq!(
                body_syntax_for(&body_type, r#"{"name": "value"}"#),
                "json",
                "object body should highlight as json"
            );
            assert_eq!(
                body_syntax_for(&body_type, "[1, 2, 3]"),
                "json",
                "array body should highlight as json"
            );
            assert_eq!(
                body_syntax_for(&body_type, "  \n {\"a\": 1} \n "),
                "json",
                "surrounding whitespace must not defeat detection"
            );
        }
    }

    #[test]
    fn plain_text_stays_plain() {
        assert_eq!(body_syntax_for(&BodyType::Text, "hello world"), "txt");
        assert_eq!(body_syntax_for(&BodyType::None, ""), "txt");
        assert_eq!(body_syntax_for(&BodyType::Text, "key=value&x=1"), "txt");
    }

    /// A GraphQL query is brace-delimited exactly like JSON, so the structural
    /// sniff must not claim it — the whole query would render as broken JSON.
    #[test]
    fn graphql_queries_are_not_sniffed_as_json() {
        assert_eq!(body_syntax(&BodyType::GraphQL), "txt");
        assert_eq!(body_syntax_for(&BodyType::GraphQL, "{ me { id } }"), "txt");
        assert_eq!(
            body_syntax_for(&BodyType::GraphQL, r#"{"query":"{ me }"}"#),
            "txt"
        );
    }

    /// Detection is structural, not a parse: a half-typed body is still JSON as
    /// far as highlighting is concerned, which is the common case while editing.
    #[test]
    fn incomplete_json_is_still_treated_as_json() {
        assert!(has_json_shape("{\"a\": }"));
        assert!(has_json_shape("{,,}"));
        // But an unclosed body genuinely has no closing bracket yet.
        assert!(!has_json_shape("{\"a\": 1"));
    }

    /// Replacing the body (Format, curl import, scripts) must re-language the
    /// editor, since that path keeps the existing editor for undo history.
    #[test]
    fn replacing_body_text_updates_the_editor_syntax() {
        let mut tab = RequestTabState::new();
        tab.body_type = BodyType::Text;
        tab.reset_body_editor("plain text here");
        assert_eq!(tab.body_editor.syntax(), "txt");

        let _ = tab.replace_body_text(r#"{"now": "json"}"#.to_owned());

        assert_eq!(
            tab.body_editor.syntax(),
            "json",
            "a JSON replacement should switch the editor to json"
        );
    }
}
