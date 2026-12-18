import { memo } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import rehypeHighlight from "rehype-highlight";
import { cx } from "../../components/cx";

/** Markdown with GitHub tables and highlighted code. `streaming` adds the blinking ember caret. */
export const Markdown = memo(function Markdown({ text, streaming }: { text: string; streaming?: boolean }) {
  return (
    <div className={cx("md", streaming && "streaming")}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[[rehypeHighlight, { detect: false, ignoreMissing: true }]]}
        components={{ a: (props) => <a href={props.href} title={props.title} target="_blank" rel="noreferrer noopener">{props.children}</a> }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
});
