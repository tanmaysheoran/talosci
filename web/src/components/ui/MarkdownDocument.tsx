import { useMemo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { GateStatus } from "../diff/GateStatus";
import { ParameterValue, parseStructuredText } from "../diff/ParameterValue";

function buildComponents(report: boolean, resolveHref?: (href: string) => string): Components {
  const base: Components = {
    table: ({ children }) => (
      <div className="md-table-wrap">
        <table className="md-table">{children}</table>
      </div>
    ),
    a: ({ href, children, ...props }) => {
      const external = Boolean(href && /^https?:/i.test(href));
      const resolved = href && resolveHref && !external ? resolveHref(href) : href;
      return (
        <a
          href={resolved}
          target={external ? "_blank" : undefined}
          rel={external ? "noreferrer" : undefined}
          {...props}
        >
          {children}
        </a>
      );
    },
  };

  if (!report) return base;

  return {
    ...base,
    strong: ({ children }) => {
      const status = typeof children === "string" && children.toLowerCase();
      return status === "pass" || status === "fail" || status === "warn" || status === "skipped"
        ? <GateStatus status={status} />
        : <strong>{children}</strong>;
    },
    td: ({ node, children, ...props }) => {
      const code = node?.children.length === 1 && node.children[0];
      const text = code && code.type === "element" && code.tagName === "code" && code.children[0];
      if (text && text.type === "text" && /^[\[{]/.test(text.value.trim())) {
        const parsed = parseStructuredText(text.value);
        if (parsed.ok) {
          return <td {...props}><ParameterValue value={parsed.value} /></td>;
        }
        return (
          <td {...props}>
            <details className="parameter-value">
              <summary>Structured value</summary>
              <pre>{text.value}</pre>
            </details>
          </td>
        );
      }
      return <td {...props}>{children}</td>;
    },
  };
}

export function MarkdownDocument({
  source,
  report = false,
  resolveHref,
}: {
  source: string;
  report?: boolean;
  resolveHref?: (href: string) => string;
}) {
  const components = useMemo(
    () => buildComponents(report, resolveHref),
    [report, resolveHref],
  );
  return (
    <article className="md-doc">
      <ReactMarkdown skipHtml remarkPlugins={[remarkGfm]} components={components}>
        {source}
      </ReactMarkdown>
    </article>
  );
}
