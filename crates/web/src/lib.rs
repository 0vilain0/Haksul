use leptos::prelude::*;
use pulldown_cmark::{html, Options, Parser};

fn render_markdown(markdown: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);

    let prepared = markdown
        .replace("\\(", "<span class=\"math-inline\">")
        .replace("\\)", "</span>")
        .replace("$$", "<span class=\"math-display\">")
        .replace("$", "");
    let prepared = prepared.replace("</span><span class=\"math-display\">", "</span>");

    let mut output = String::new();
    html::push_html(&mut output, Parser::new_ext(&prepared, options));
    output
}

#[component]
pub fn TopBar() -> impl IntoView {
    view! {
        <header class="top-bar">
            <div class="top-bar-inner">
                <a class="wordmark" href="/" aria-label="Haksul home">"Haksul"</a>
                <nav class="auth-controls" aria-label="Account">
                    <a class="button button-secondary" href="/signin">"Sign in"</a>
                    <a class="button button-primary" href="/register">"Register"</a>
                </nav>
            </div>
        </header>
        <style>
            {r#"
:root {
  color-scheme: light;
  --ink: #171717;
  --muted: #626262;
  --line: #d4d4d4;
  --paper: #ffffff;
  --soft: #f6f6f4;
  --accent: #183a2d;
}
* { box-sizing: border-box; }
body {
  margin: 0;
  background: var(--paper);
  color: var(--ink);
  font-family: Georgia, "Times New Roman", serif;
  -webkit-font-smoothing: antialiased;
}
.top-bar { border-bottom: 1px solid var(--line); background: #fff; }
.top-bar-inner {
  max-width: 1180px;
  height: 64px;
  margin: 0 auto;
  padding: 0 24px;
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.wordmark {
  color: var(--ink);
  text-decoration: none;
  font-size: 22px;
  font-weight: 700;
  letter-spacing: -0.02em;
}
.auth-controls { display: flex; gap: 8px; }
.button {
  height: 36px;
  display: inline-flex;
  align-items: center;
  padding: 0 14px;
  border: 1px solid var(--ink);
  border-radius: 3px;
  color: var(--ink);
  background: #fff;
  text-decoration: none;
  font: 600 14px Arial, Helvetica, sans-serif;
}
.button-primary { color: #fff; background: var(--accent); border-color: var(--accent); }
.layout {
  max-width: 1180px;
  margin: 0 auto;
  padding: 44px 24px 80px;
  display: grid;
  grid-template-columns: minmax(0, 700px) 260px;
  gap: 48px;
  align-items: start;
}
.question { min-width: 0; }
.question h1 {
  margin: 0 0 16px;
  font-size: 36px;
  line-height: 1.12;
  letter-spacing: -0.025em;
}
.question-meta {
  margin: 0 0 28px;
  color: var(--muted);
  font: 14px Arial, Helvetica, sans-serif;
}
.question-body {
  padding: 24px 0;
  border-top: 1px solid var(--line);
  border-bottom: 1px solid var(--line);
  line-height: 1.65;
  font-size: 18px;
}
.question-body p:first-child { margin-top: 0; }
.question-body p:last-child { margin-bottom: 0; }
.answer-heading {
  margin: 36px 0 0;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--line);
  font: 700 15px Arial, Helvetica, sans-serif;
  text-transform: uppercase;
  letter-spacing: 0.08em;
}
.empty-answer {
  padding: 28px 0;
  color: var(--muted);
  border-bottom: 1px solid var(--line);
  font: 15px Arial, Helvetica, sans-serif;
}
.citations {
  border-left: 1px solid var(--line);
  padding-left: 24px;
}
.citations h2 {
  margin: 0 0 14px;
  font: 700 14px Arial, Helvetica, sans-serif;
  text-transform: uppercase;
  letter-spacing: 0.08em;
}
.citation-count {
  margin: 0;
  color: var(--muted);
  font: 14px Arial, Helvetica, sans-serif;
}
.math-inline, .math-display {
  display: inline;
  font-family: "Times New Roman", serif;
  font-style: italic;
}
.math-display {
  display: block;
  margin: 16px 0;
  text-align: center;
}
@media (max-width: 820px) {
  .layout { grid-template-columns: 1fr; gap: 32px; }
  .citations { border-left: 0; border-top: 1px solid var(--line); padding: 24px 0 0; }
  .question h1 { font-size: 30px; }
}
"#}
        </style>
    }
}

#[component]
pub fn QuestionDetail(
    #[prop(optional)] title: Option<String>,
    #[prop(optional)] body: Option<String>,
) -> impl IntoView {
    let title = title.unwrap_or_else(|| "Question".to_string());
    let body = body.unwrap_or_default();

    view! {
        <main class="layout">
            <article class="question">
                <h1>{title}</h1>
                <p class="question-meta">{"0 answers"}</p>
                <div class="question-body" inner_html=render_markdown(&body)></div>
                <h2 class="answer-heading">{"Answers"}</h2>
                <div class="empty-answer">{"0 answers"}</div>
            </article>
            <aside class="citations" aria-label="Citations">
                <h2>{"Citations"}</h2>
                <p class="citation-count">{"0 citations"}</p>
            </aside>
        </main>
    }
}

#[component]
pub fn App() -> impl IntoView {
    view! {
        <TopBar/>
        <QuestionDetail/>
    }
}
