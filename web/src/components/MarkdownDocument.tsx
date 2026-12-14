import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { GateStatus } from "./GateStatus";
import { ParameterValue, parseStructuredText } from "./ParameterValue";

const components: Components = {
  table: ({ children }) => <div className="md-table-wrap"><table className="md-table">{children}</table></div>,
  a: ({ href, children, ...props }) => (
    <a href={href} target={href && /^https?:/i.test(href) ? "_blank" : undefined}
      rel={href && /^https?:/i.test(href) ? "noreferrer" : undefined} {...props}>
      {children}
    </a>
  ),
};

const reportComponents: Components = {
  ...components,
  strong: ({ children }) => {
    const status = typeof children === "string" && children.toLowerCase();
    return status === "pass" || status === "fail" || status === "warn" || status === "skipped"
      ? <GateStatus status={status} /> : <strong>{children}</strong>;
  },
  td: ({ node, children, ...props }) => {
    const code = node?.children.length === 1 && node.children[0];
    const text = code && code.type === "element" && code.tagName === "code" && code.children[0];
    if (text && text.type === "text" && /^[\[{]/.test(text.value.trim())) {
      const parsed = parseStructuredText(text.value);
      if (parsed.ok) {
        return <td {...props}><ParameterValue value={parsed.value} /></td>;
      }
      return <td {...props}><details className="parameter-value"><summary>Structured value</summary>
        <pre>{text.value}</pre></details></td>;
    }
    return <td {...props}>{children}</td>;
  },
};

export function MarkdownDocument({ source, report = false }: { source: string; report?: boolean }) {
  return <article className="md-doc">
    <ReactMarkdown skipHtml remarkPlugins={[remarkGfm]} components={report ? reportComponents : components}>
      {source}
    </ReactMarkdown>
  </article>;
}
