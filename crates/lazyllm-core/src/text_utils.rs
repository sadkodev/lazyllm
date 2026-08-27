use regex::Regex;

/// Strip channel-style thinking blocks from LLM output.
/// Handles `<|channel|>thought...<channel|>` and `<|channel|>(anything)<channel|>` tags.
/// Returns (`cleaned_text`, `bytes_removed`).
#[must_use]
pub fn strip_thinking_blocks(text: &str) -> (String, usize) {
    let re = Regex::new(r"<\|channel\|>[\s\S]*?<channel\|>").unwrap();
    let cleaned = re.replace_all(text, "").to_string();
    let removed = text.len().saturating_sub(cleaned.len());
    (cleaned, removed)
}

/// Convert channel-style thinking blocks to fenced code blocks with the
/// "thinking" label, so the markdown renderer can apply dimmed styling.
/// Handles `<|channel|>thought...<channel|>` tags from Gemma4 reasoning.
#[must_use]
pub fn extract_channel_thinking(text: &str) -> String {
    let re = Regex::new(r"<\|channel\|>([\s\S]*?)<channel\|>").unwrap();
    re.replace_all(text, |caps: &regex::Captures| {
        let content = caps.get(1).unwrap().as_str().trim();
        if content.is_empty() {
            String::new()
        } else {
            format!("```thinking\n{content}\n```")
        }
    }).to_string()
}

/// Extract XML-style `<thinking>content</thinking>` blocks and convert them
/// to fenced code blocks with the "thinking" label, so the markdown renderer
/// can apply dimmed styling. Non-thinking text passes through unchanged.
#[must_use]
pub fn extract_xml_thinking(text: &str) -> String {
    let re = Regex::new(r"<thinking>([\s\S]*?)</thinking>").unwrap();
    re.replace_all(text, |caps: &regex::Captures| {
        let content = caps.get(1).unwrap().as_str().trim();
        if content.is_empty() {
            String::new()
        } else {
            format!("```thinking\n{content}\n```")
        }
    }).to_string()
}

/// Combined preprocessing: extract XML and channel-style thinking tags into
/// fenced code blocks so the user can see what the model reasoned about.
#[must_use]
pub fn preprocess_llm_output(text: &str) -> String {
    let with_thinking = extract_xml_thinking(text);
    
    extract_channel_thinking(&with_thinking)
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
    fn test_extract_channel_thinking_basic() {
        let input = "Hello <|channel|>let me reason about this<channel|> world";
        let result = extract_channel_thinking(input);
        assert!(result.contains("```thinking\nlet me reason about this\n```"));
        assert!(!result.contains("<|channel|>"));
        assert!(!result.contains("<channel|>"));
    }

    #[test]
    fn test_extract_channel_thinking_empty() {
        let input = "Hello <|channel|><channel|> world";
        let result = extract_channel_thinking(input);
        assert_eq!(result, "Hello  world");
    }

    #[test]
    fn test_extract_channel_thinking_none() {
        let input = "Hello world";
        let result = extract_channel_thinking(input);
        assert_eq!(result, "Hello world");
    }

    #[test]
    fn test_extract_channel_thinking_multiple() {
        let input = "start <|channel|>think1<channel|> middle <|channel|>think2<channel|> end";
        let result = extract_channel_thinking(input);
        assert!(result.contains("```thinking\nthink1\n```"));
        assert!(result.contains("```thinking\nthink2\n```"));
    }

    #[test]
    fn test_preprocess_combined() {
        let input = "Hello <|channel|>hidden reasoning<channel|> <thinking>xml thought</thinking> world";
        let result = preprocess_llm_output(input);
        assert!(!result.contains("<|channel|>"));
        assert!(!result.contains("<channel|>"));
        assert!(!result.contains("<thinking>"));
        assert!(!result.contains("</thinking>"));
        assert!(result.contains("```thinking\nhidden reasoning\n```"));
        assert!(result.contains("```thinking\nxml thought\n```"));
    }
}
