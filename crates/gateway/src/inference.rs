use anyhow::Result;
use common::ai::{Ask, Llm};
use meter::{Usage, count_tokens};

#[derive(Debug, Clone)]
pub struct Completion {
    pub text: String,
    pub usage: Usage,
    pub model: String,
}

pub async fn run(llm: Option<&Llm>, stub_model: &str, prompt: &str, max_output_tokens: u64) -> Result<Completion> {
    let Some(llm) = llm else {
        return Ok(run_stub(stub_model, prompt, max_output_tokens));
    };
    let reply = llm.ask(&Ask { system: None, prompt, max_tokens: max_output_tokens }).await?;
    let text = strip_reasoning(&reply.text);
    anyhow::ensure!(!text.is_empty(), "the model returned an empty completion");
    let usage = Usage {
        input_tokens: reply.input_tokens.unwrap_or_else(|| count_tokens(prompt)),
        output_tokens: reply.output_tokens.unwrap_or_else(|| count_tokens(&text)).min(max_output_tokens),
    };
    Ok(Completion { text, usage, model: reply.model })
}

fn strip_reasoning(text: &str) -> String {
    match (text.find("<think>"), text.find("</think>")) {
        (Some(start), Some(end)) if end > start => {
            format!("{}{}", &text[..start], &text[end + "</think>".len()..])
                .trim()
                .to_owned()
        }
        _ => text.trim().to_owned(),
    }
}

fn run_stub(model: &str, prompt: &str, max_output_tokens: u64) -> Completion {
    let words: Vec<&str> = prompt.split_whitespace().collect();
    let subject = words
        .iter()
        .filter(|w| w.len() > 3)
        .take(6)
        .copied()
        .collect::<Vec<_>>()
        .join(" ");

    let mut text = format!(
        "[{model}] Answering a {} word prompt about \"{}\".\n\n",
        words.len(),
        if subject.is_empty() { "the request" } else { &subject }
    );
    text.push_str(
        "This completion is served only after the mandate check passed and the x402 \
         payment was verified; the payer-signed TransferTransaction settles on Hedera \
         once this answer is ready. Connect an AI provider in the dashboard (Settings) \
         to replace this stub with real inference.",
    );

    let budget = (max_output_tokens.saturating_mul(4)) as usize;
    if text.chars().count() > budget {
        text = text.chars().take(budget).collect();
    }

    Completion {
        usage: Usage {
            input_tokens: count_tokens(prompt),
            output_tokens: count_tokens(&text),
        },
        text,
        model: model.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_blocks_are_dropped_from_the_answer() {
        assert_eq!(strip_reasoning("<think>hmm, ok</think>\n\nThe answer."), "The answer.");
        assert_eq!(strip_reasoning("  Plain answer. "), "Plain answer.");
        assert_eq!(strip_reasoning("<think>unterminated"), "<think>unterminated");
    }

    #[test]
    fn stub_respects_the_output_budget() {
        let small = run_stub("echo-1", "explain hashgraph consensus", 8);
        assert!(small.usage.output_tokens <= 12, "budget must cap output");
        let large = run_stub("echo-1", "explain hashgraph consensus", 256);
        assert!(large.usage.output_tokens > small.usage.output_tokens);
    }
}
