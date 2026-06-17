import { Component, createMemo } from "solid-js";
import { marked } from "marked";
import markedKatex from "marked-katex-extension";
import "katex/dist/katex.min.css";

marked.setOptions({ gfm: true, breaks: true });
marked.use(
  markedKatex({
    throwOnError: false,
    nonStandard: true,
    output: "html",
  }),
);

type MarkdownProps = {
  content: string;
  streaming?: boolean;
};

/** Convert \(...\) and \[...\] delimiters to $ / $$ for KaTeX. */
function normalizeMathDelimiters(content: string): string {
  return content
    .replace(/\\\[([\s\S]*?)\\\]/g, (_, latex: string) => `\n$$\n${latex.trim()}\n$$\n`)
    .replace(/\\\(([\s\S]*?)\\\)/g, (_, latex: string) => `$${latex.trim()}$`);
}

/**
 * During streaming, escape unclosed $ / $$ delimiters so partial LaTeX
 * renders as plain text until the block is complete.
 */
function guardIncompleteMath(content: string): string {
  let text = content;

  const displayOpens = (text.match(/(?<!\\)\$\$/g) ?? []).length;
  if (displayOpens % 2 === 1) {
    const lastOpen = text.lastIndexOf("$$");
    text = `${text.slice(0, lastOpen)}\\$\\$${text.slice(lastOpen + 2)}`;
  }

  const withoutDisplay = text.replace(/(?<!\\)\$\$[\s\S]*?(?<!\\)\$\$/g, "");
  const inlineOpens = (withoutDisplay.match(/(?<!\\)\$/g) ?? []).length;
  if (inlineOpens % 2 === 1) {
    for (let i = text.length - 1; i >= 0; i--) {
      if (text[i] !== "$" || text[i - 1] === "\\") continue;
      if (text[i - 1] === "$" || text[i + 1] === "$") continue;
      return `${text.slice(0, i)}\\$${text.slice(i + 1)}`;
    }
  }

  return text;
}

function prepareContent(content: string, streaming: boolean): string {
  const normalized = normalizeMathDelimiters(content);
  return streaming ? guardIncompleteMath(normalized) : normalized;
}

export const Markdown: Component<MarkdownProps> = (props) => {
  const html = createMemo(() => {
    const prepared = prepareContent(props.content, !!props.streaming);
    return marked.parse(prepared, { async: false }) as string;
  });

  return (
    <div
      class="markdown-body"
      classList={{ streaming: !!props.streaming }}
      innerHTML={html()}
    />
  );
};
