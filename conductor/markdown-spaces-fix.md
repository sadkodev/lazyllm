# Objective
Fix an issue in `MarkdownRenderer` where an extra space is incorrectly inserted between words, causing text to be rendered with double spaces.

# Key Files & Context
- `src/ui/components/markdown.rs`: Contains the text tokenization and wrapping logic for Markdown.

# Implementation Steps
1. **Update `tokenize_bold`**:
   - Replace the use of `split_whitespace()` with an iteration that correctly identifies and emits `RichToken::Space` for whitespace characters and `RichToken::Word` for non-whitespace characters.
   - This ensures spaces are faithfully represented in the token stream, including trailing/leading spaces inside formatting markers.

2. **Fix `wrap_rich_text`**:
   - Remove the manual injection of `Span::raw(" ")` and the associated `+ 1` length adjustment when a `RichToken::Word` is processed.
   - Now it will only rely on `RichToken::Space` from the tokenizer to separate words.

3. **Fix `wrap_list_item`**:
   - Similar to `wrap_rich_text`, remove the manual space injection `Span::raw(" ")` and the `+ 1` length adjustment when processing `RichToken::Word`.
   - Update the `RichToken::Space` handling to consume the token (`token_idx += 1`) before `break`ing if it exceeds `max_width`, ensuring it doesn't wrap to the start of the next line.

# Verification & Testing
- Run the application and check markdown rendering in the TUI (especially lists and regular paragraphs).
- Verify that words are separated by exactly one space (unless the original markdown had multiple).
- Verify that text wrapping works correctly without bleeding outside the terminal boundaries.