use regex::Regex;

/// Strip channel-style thinking blocks from LLM output.
/// Handles `<|channel|>thought...<channel|>` and `<|channel|>(anything)<channel|>` tags.
/// Returns (cleaned_text, bytes_removed).
pub fn strip_thinking_blocks(text: &str) -> (String, usize) {
    let re = Regex::new(r"<\|channel\|>[\s\S]*?<channel\|>").unwrap();
    let cleaned = re.replace_all(text, "").to_string();
    let removed = text.len().saturating_sub(cleaned.len());
    (cleaned, removed)
}

/// Extract XML-style `<thinking>content</thinking>` blocks and convert them
/// to fenced code blocks with the "thinking" label, so the markdown renderer
/// can apply dimmed styling. Non-thinking text passes through unchanged.
pub fn extract_xml_thinking(text: &str) -> String {
    let re = Regex::new(r"<thinking>([\s\S]*?)</thinking>").unwrap();
    re.replace_all(text, |caps: &regex::Captures| {
        let content = caps.get(1).unwrap().as_str().trim();
        if content.is_empty() {
            String::new()
        } else {
            format!("```thinking\n{}\n```", content)
        }
    }).to_string()
}

/// Combined preprocessing: first extract XML thinking tags into fenced blocks,
/// then strip channel-style thinking blocks entirely.
pub fn preprocess_llm_output(text: &str) -> String {
    let with_thinking = extract_xml_thinking(text);
    let (cleaned, _removed) = strip_thinking_blocks(&with_thinking);
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_thinking_blocks_basic() {
        let input = "Hello <|channel|>thought this is thinking<channel|> world";
        let (cleaned, removed) = strip_thinking_blocks(input);
        assert_eq!(cleaned, "Hello  world");
        assert!(removed > 0);
    }

    #[test]
    fn test_strip_thinking_blocks_none() {
        let input = "Hello world";
        let (cleaned, removed) = strip_thinking_blocks(input);
        assert_eq!(cleaned, "Hello world");
        assert_eq!(removed, 0);
    }

    #[test]
    fn test_strip_thinking_blocks_multiple() {
        let input = "start <|channel|>think1<channel|> middle <|channel|>think2<channel|> end";
        let (cleaned, removed) = strip_thinking_blocks(input);
        assert_eq!(cleaned, "start  middle  end");
        assert!(removed > 0);
    }

    #[test]
    fn test_extract_xml_thinking_basic() {
        let input = "Hello <thinking>let me think about this</thinking> world";
        let result = extract_xml_thinking(input);
        assert_eq!(result, "Hello ```thinking\nlet me think about this\n``` world");
    }

    #[test]
    fn test_extract_xml_thinking_empty() {
        let input = "Hello <thinking></thinking> world";
        let result = extract_xml_thinking(input);
        assert_eq!(result, "Hello  world");
    }

    #[test]
    fn test_extract_xml_thinking_none() {
        let input = "Hello world";
        let result = extract_xml_thinking(input);
        assert_eq!(result, "Hello world");
    }

    #[test]
    fn test_extract_xml_thinking_multiline() {
        let input = "Before <thinking>line1\nline2\nline3</thinking> After";
        let result = extract_xml_thinking(input);
        assert!(result.contains("```thinking\nline1\nline2\nline3\n```"));
    }

    #[test]
    fn test_preprocess_combined() {
        let input = "Hello <|channel|>hidden<channel|> <thinking>visible thought</thinking> world";
        let result = preprocess_llm_output(input);
        assert!(!result.contains("<|channel|>"));
        assert!(!result.contains("<channel|>"));
        assert!(!result.contains("<thinking>"));
        assert!(result.contains("```thinking\nvisible thought\n```"));
    }
}
