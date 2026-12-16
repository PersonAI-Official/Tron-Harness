import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { useTranslation } from "react-i18next";

import { cn } from "@/shared/lib/utils";

const ALLOWED_EXTERNAL_IMAGE_HOSTS = new Set([
  "raw.githubusercontent.com",
  "user-images.githubusercontent.com",
  "camo.githubusercontent.com",
  "private-user-images.githubusercontent.com",
  "avatars.githubusercontent.com",
  "github.com",
]);

function safeExternalLinkHref(href?: string): string | null {
  if (!href) return null;
  try {
    const parsed = new URL(href);
    if (parsed.protocol === "https:" || parsed.protocol === "mailto:") {
      return parsed.toString();
    }
    return null;
  } catch {
    return null;
  }
}

function safeExternalImageSrc(src?: string): string | null {
  if (!src) return null;
  try {
    const parsed = new URL(src);
    if (
      parsed.protocol === "https:" &&
      ALLOWED_EXTERNAL_IMAGE_HOSTS.has(parsed.hostname.toLowerCase())
    ) {
      return parsed.toString();
    }
    return null;
  } catch {
    return null;
  }
}

const UNTRUSTED_EXTERNAL_COMPONENTS: Components = {
  a: ({ href, children }) => {
    const safeHref = safeExternalLinkHref(href);
    if (!safeHref) {
      return <span>{children}</span>;
    }
    return (
      <a href={safeHref} target="_blank" rel="noopener noreferrer">
        {children}
      </a>
    );
  },
  img: ({ src, alt }) => {
    const safeSrc = safeExternalImageSrc(src);
    if (!safeSrc) {
      return alt ? (
        <span className="text-xs text-[var(--color-on-surface-variant)]">
          [{alt}]
        </span>
      ) : null;
    }
    return (
      <img
        src={safeSrc}
        alt={alt ?? ""}
        loading="lazy"
        referrerPolicy="no-referrer"
        className="my-2 max-w-full rounded"
      />
    );
  },
};

interface MarkdownContentProps {
  ariaLabel?: string;
  className?: string;
  content?: string | null;
  emptyMessage?: string;
  /** Restrict links and images when rendering untrusted external Markdown (e.g. GitHub READMEs). */
  untrustedExternal?: boolean;
}

export function MarkdownContent({
  ariaLabel,
  className,
  content,
  emptyMessage,
  untrustedExternal = false,
}: MarkdownContentProps) {
  const { t } = useTranslation("common");
  const value = content?.trim();

  if (!value) {
    return (
      <div
        aria-label={ariaLabel}
        className={cn(
          "min-h-6 py-1 text-[length:var(--tron-system-font-size)] leading-6 text-[var(--color-on-surface)]",
          className,
        )}
      >
        <span className="text-[var(--color-on-surface-variant)]">
          {emptyMessage ?? t("content.none")}
        </span>
      </div>
    );
  }

  return (
    <div
      aria-label={ariaLabel}
      data-tron-selectable=""
      className={cn(
        "min-h-6 min-w-0 max-w-full overflow-hidden py-1 text-[length:var(--tron-system-font-size)] leading-7 text-[var(--color-on-surface)] [overflow-wrap:anywhere]",
        "[&_a]:text-[var(--color-primary)] [&_a]:underline-offset-2 hover:[&_a]:underline",
        "[&_blockquote]:mb-3 [&_blockquote]:border-l-2 [&_blockquote]:border-[var(--color-outline-variant)] [&_blockquote]:pl-4 [&_blockquote]:text-[var(--color-on-surface-variant)]",
        "[&_code]:rounded-md [&_code]:bg-[var(--color-surface-container-high)] [&_code]:text-[var(--color-on-surface)] [&_code]:px-[0.35em] [&_code]:py-[0.15em] [&_code]:font-mono [&_code]:text-[85%]",
        "[&_h1]:mb-4 [&_h1]:break-words [&_h1]:text-2xl [&_h1]:font-semibold [&_h1]:leading-tight",
        "[&_h2]:mb-3 [&_h2]:break-words [&_h2]:text-xl [&_h2]:font-semibold [&_h2]:leading-tight",
        "[&_h3]:mb-2 [&_h3]:break-words [&_h3]:text-lg [&_h3]:font-semibold [&_h3]:leading-tight",
        "[&_hr]:my-4 [&_hr]:border-[var(--color-outline-variant)]",
        "[&_li]:mb-1 [&_li]:break-words",
        "[&_ol]:mb-3 [&_ol]:list-decimal [&_ol]:pl-5",
        "[&_p]:mb-3 [&_p]:break-words [&_p:last-child]:mb-0",
        "[&_pre]:mb-3 [&_pre]:max-w-full [&_pre]:overflow-x-auto [&_pre]:rounded-md [&_pre]:border [&_pre]:border-[var(--color-outline-variant)] [&_pre]:bg-[var(--color-surface-container-low)] [&_pre]:text-[var(--color-on-surface)] [&_pre]:p-4 [&_pre]:leading-[1.45] [&_pre]:[overflow-wrap:normal]",
        "[&_pre_code]:rounded-none [&_pre_code]:bg-transparent [&_pre_code]:p-0 [&_pre_code]:text-[0.85rem] [&_pre_code]:leading-[1.45]",
        "[&_table]:mb-3 [&_table]:block [&_table]:max-w-full [&_table]:overflow-x-auto [&_table]:rounded-lg",
        "[&_tbody_tr]:border-b [&_tbody_tr]:border-[var(--color-outline-variant)] [&_tbody_tr:last-child]:border-b-0",
        "[&_td]:px-3 [&_td]:py-2 [&_td]:align-top",
        "[&_th]:border-b [&_th]:border-[var(--color-outline-variant)] [&_th]:px-3 [&_th]:py-2 [&_th]:text-left [&_th]:font-semibold",
        "[&_ul]:mb-3 [&_ul]:list-disc [&_ul]:pl-5",
        className,
      )}
    >
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={
          untrustedExternal ? UNTRUSTED_EXTERNAL_COMPONENTS : undefined
        }
      >
        {value}
      </ReactMarkdown>
    </div>
  );
}
