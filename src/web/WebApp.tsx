import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEvent,
  type MouseEvent,
  type MutableRefObject,
} from "react";
import DesktopUpgrade from "./DesktopUpgrade";
import type { PageDropHandler, PendingPageDrop } from "./WebEditor";
import { getDonateLinks } from "../donate";
import FeedbackSection from "./FeedbackSection";
import "./WebApp.css";

const MARKETING_ASSET_BASE = import.meta.env.DEV ? "/site/marketing-assets" : "/marketing-assets";

function Logo() {
  return (
    <a className="web-logo" href="/" aria-label="vidcord home">
      <picture className="portfolio-ui__button-face">
        <source
          type="image/webp"
          srcSet={`${MARKETING_ASSET_BASE}/icon-64.webp 64w, ${MARKETING_ASSET_BASE}/icon-128.webp 128w`}
          sizes="44px"
        />
        <img className="web-logo-mark" src="/icon.png" alt="" width={44} height={44} />
      </picture>
    </a>
  );
}

type SiteNavLink = {
  href: string;
  label: string;
  external?: boolean;
};

const SITE_NAV_LINKS: readonly SiteNavLink[] = [
  { href: "#desktop-app", label: "Desktop App" },
  { href: "#web-editor", label: "Web Demo" },
  { href: "#workflow", label: "How It Works" },
  { href: "#integrations", label: "Open With" },
  { href: "#faq", label: "FAQ" },
  { href: "#download", label: "Downloads" },
  { href: "#support", label: "Support" },
  { href: "#feedback", label: "Feedback" },
  { href: "https://github.com/cyroz1/vidcord", label: "GitHub", external: true },
] as const;

function getSectionId(): string {
  const fragment = window.location.hash.slice(1);
  const path = window.location.pathname.replace(/^\/|\/$/g, "");
  try {
    return decodeURIComponent(fragment || (path === "downloads" ? "download" : path));
  } catch {
    return "";
  }
}

const PAGE_REVEAL_SELECTOR = [
  ".web-marketing > :is(.web-editor-slot, .browser-section)",
  ".web-marketing > .feature-band > article",
  ".web-marketing > section:not(.hero, .browser-section) > .section-heading",
  ".web-marketing > .detail-section > *",
  ".web-marketing :is(.workflow-grid, .integration-grid, .faq-grid, .ffmpeg-install-grid, .download-grid) > article",
  ".web-marketing > .download-section > :is(.download-heading, .ffmpeg-callout)",
  ":scope > :is(.donate-section, .feedback-section, .site-footer)",
].join(", ");

function handleSiteNavigation(event: MouseEvent<HTMLAnchorElement>) {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }

  const link = event.currentTarget;
  const disclosure = link.closest("details");
  if (disclosure) disclosure.open = false;

  const target = document.getElementById(link.hash.slice(1));
  const scroller = link.closest<HTMLElement>(".web-app");
  if (
    !target ||
    !scroller ||
    link.origin !== window.location.origin ||
    !("onscrollend" in scroller)
  )
    return;

  // The editor can change the page height while a section scroll is in progress.
  // Settle at the same anchor after the browser finishes that first scroll.
  scroller.addEventListener(
    "scrollend",
    () => {
      if (window.location.hash === link.hash) target.scrollIntoView({ block: "start" });
    },
    { once: true, signal: AbortSignal.timeout(1600) }
  );
}

function SiteNavigation({ className }: { className: string }) {
  return (
    <nav className={className} aria-label="Site navigation">
      {SITE_NAV_LINKS.map((link) => (
        <a
          key={link.href}
          href={link.href}
          rel={link.external ? "noreferrer" : undefined}
          target={link.external ? "_blank" : undefined}
          onClick={handleSiteNavigation}
        >
          {link.label}
          {link.external && (
            <svg aria-hidden="true" viewBox="0 0 24 24">
              <path d="M7 17 17 7m0 0H9m8 0v8" />
            </svg>
          )}
        </a>
      ))}
    </nav>
  );
}

const LazyWebEditor = lazy(async () => {
  try {
    return await import("./WebEditor");
  } catch (error) {
    if (import.meta.env.PROD) {
      // A tab can outlive a deploy that replaces its lazy-loaded chunks.
      // Reload only when a fresh document confirms the entry point changed.
      const entrySelector = 'script[type="module"][src]';
      const currentEntry = document.querySelector(entrySelector)?.getAttribute("src");
      const freshEntry = await fetch(window.location.href, { cache: "no-store" })
        .then(async (response) => {
          if (!response.ok) return null;
          const freshDocument = new DOMParser().parseFromString(await response.text(), "text/html");
          return freshDocument.querySelector(entrySelector)?.getAttribute("src");
        })
        .catch(() => null);
      if (currentEntry && freshEntry && currentEntry !== freshEntry) window.location.reload();
    }
    throw error;
  }
});
const WEB_EDITOR_ROOT_MARGIN = "400px 0px";

type WebEditorLoaderProps = {
  dropHandlerRef: MutableRefObject<PageDropHandler | null>;
};

function WebEditorLoader({ dropHandlerRef }: WebEditorLoaderProps) {
  const [editorRequested, setEditorRequested] = useState(() => getSectionId() === "web-editor");
  const [pendingDrop, setPendingDrop] = useState<PendingPageDrop | null>(null);
  const editorSlotRef = useRef<HTMLDivElement>(null);
  const editorDropHandlerRef = useRef<PageDropHandler | null>(null);
  const nextDropIdRef = useRef(0);

  const handlePageDrop = useCallback((files: readonly File[]) => {
    if (editorDropHandlerRef.current) {
      editorDropHandlerRef.current(files);
      return;
    }

    if (files.length === 0) return;
    const id = ++nextDropIdRef.current;
    setPendingDrop({ id, files: [...files] });
    setEditorRequested(true);
  }, []);

  const handlePendingDropHandled = useCallback((dropId: number) => {
    setPendingDrop((current) => (current?.id === dropId ? null : current));
  }, []);

  useLayoutEffect(() => {
    dropHandlerRef.current = handlePageDrop;
    return () => {
      if (dropHandlerRef.current === handlePageDrop) {
        dropHandlerRef.current = null;
      }
    };
  }, [dropHandlerRef, handlePageDrop]);

  useEffect(() => {
    const loadForEditorAnchor = () => {
      if (getSectionId() === "web-editor") setEditorRequested(true);
    };

    window.addEventListener("hashchange", loadForEditorAnchor);
    return () => window.removeEventListener("hashchange", loadForEditorAnchor);
  }, []);

  useEffect(() => {
    if (editorRequested) return;
    const target = editorSlotRef.current;

    if (!target || typeof IntersectionObserver === "undefined") {
      setEditorRequested(true);
      return;
    }

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setEditorRequested(true);
          observer.disconnect();
        }
      },
      { rootMargin: WEB_EDITOR_ROOT_MARGIN }
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [editorRequested]);

  return (
    <div ref={editorSlotRef} className="web-editor-slot" id="web-editor">
      {editorRequested ? (
        <Suspense
          fallback={
            <div className="web-editor-loading" role="status">
              Loading browser editor…
            </div>
          }
        >
          <LazyWebEditor
            dropHandlerRef={editorDropHandlerRef}
            pendingDrop={pendingDrop}
            onPendingDropHandled={handlePendingDropHandled}
          />
        </Suspense>
      ) : (
        <div className="web-editor-loading">
          The browser editor loads as you reach this section.
        </div>
      )}
    </div>
  );
}

function WebApp() {
  const pageRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const dropHandlerRef = useRef<PageDropHandler | null>(null);
  const handlePageDrop = useCallback((event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    dropHandlerRef.current?.(Array.from(event.dataTransfer.files));
  }, []);

  useLayoutEffect(() => {
    // Initial deep links mount after the browser's native fragment scroll.
    // Subsequent link clicks use the scroll container's CSS scroll behavior.
    document
      .getElementById(getSectionId())
      ?.scrollIntoView({ block: "start", behavior: "instant" });
  }, []);

  useEffect(() => {
    const root = pageRef.current;
    if (!root || typeof IntersectionObserver === "undefined") return;

    const targets = root.querySelectorAll<HTMLElement>(PAGE_REVEAL_SELECTOR);
    const observer = new IntersectionObserver(
      (entries) => {
        for (const { target, isIntersecting } of entries) {
          if (!isIntersecting) continue;
          target.setAttribute("data-scroll-reveal", "visible");
          observer.unobserve(target);
        }
      },
      { root }
    );

    for (const target of targets) {
      target.dataset.scrollReveal = "pending";
      observer.observe(target);
    }

    return () => {
      observer.disconnect();
      for (const target of targets) delete target.dataset.scrollReveal;
    };
  }, []);

  return (
    <div
      ref={pageRef}
      className="web-app portfolio-ui"
      onDragOver={(event) => event.preventDefault()}
      onDrop={handlePageDrop}
      onScroll={({ currentTarget }) => {
        const header = headerRef.current;
        const main = mainRef.current;
        if (!header || !main) return;

        const overlaps = main.getBoundingClientRect().top < header.getBoundingClientRect().bottom;
        currentTarget.toggleAttribute("data-nav-overlap", overlaps);
        const title = main.querySelector("h1");
        currentTarget.toggleAttribute(
          "data-show-back-to-top",
          !!title && title.getBoundingClientRect().bottom < header.getBoundingClientRect().bottom
        );
      }}
    >
      <header ref={headerRef} className="web-header">
        <Logo />
        <SiteNavigation className="web-header-nav" />
        <details className="web-mobile-navigation">
          <summary className="web-mobile-menu-button" aria-label="Open navigation">
            <span className="portfolio-ui__button-face">
              <svg aria-hidden="true" viewBox="0 0 24 24">
                <path d="M4 7h16M4 12h16M4 17h16" />
              </svg>
            </span>
          </summary>
          <SiteNavigation className="web-mobile-nav" />
        </details>
        <button
          className="back-to-top"
          type="button"
          aria-label="Back to top"
          onClick={() => {
            headerRef.current
              ?.querySelector<HTMLElement>(".web-logo")
              ?.focus({ preventScroll: true });
            pageRef.current?.scrollTo({ top: 0 });
          }}
        >
          <span className="portfolio-ui__button-face" aria-hidden="true">
            ↑
          </span>
        </button>
      </header>

      <main ref={mainRef} className="web-main">
        <DesktopUpgrade>
          <WebEditorLoader dropHandlerRef={dropHandlerRef} />
        </DesktopUpgrade>
      </main>

      <section className="donate-section" id="support" aria-labelledby="donate-title">
        <div>
          <h2 id="donate-title">Support vidcord</h2>
          <p>
            vidcord is free and open source. If it saves you time, consider sponsoring development.
          </p>
        </div>
        <div className="donate-actions">
          {getDonateLinks().map((link) => (
            <a
              key={link.label}
              className="button button-secondary"
              href={link.url}
              target="_blank"
              rel="noreferrer"
            >
              <span className="portfolio-ui__button-face">
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M8 14C4 10.5 2 8 2 5.8 2 3.8 3.6 2.4 5.4 2.4c1.2 0 2.2.7 2.6 1.8.4-1.1 1.4-1.8 2.6-1.8 1.8 0 3.4 1.4 3.4 3.4 0 2.2-2 4.7-6 8.2Z" />
                </svg>
                <span>{link.label}</span>
              </span>
            </a>
          ))}
        </div>
      </section>

      <FeedbackSection />

      <footer className="site-footer">
        <div>
          <a className="footer-brand" href="#desktop-app">
            <picture>
              <source
                type="image/webp"
                srcSet={`${MARKETING_ASSET_BASE}/icon-64.webp 64w, ${MARKETING_ASSET_BASE}/icon-128.webp 128w`}
                sizes="34px"
              />
              <img src={`${MARKETING_ASSET_BASE}/icon.png`} width="128" height="128" alt="" />
            </picture>
            <span>vidcord</span>
          </a>
          <p>Local video compression for Discord upload limits.</p>
        </div>
        <nav aria-label="Footer navigation">
          <a href="https://github.com/cyroz1/vidcord" target="_blank" rel="noreferrer">
            GitHub
          </a>
          <a href="https://github.com/cyroz1/vidcord/issues" target="_blank" rel="noreferrer">
            Issues
          </a>
          <a
            href="https://github.com/cyroz1/vidcord/blob/main/LICENSE"
            target="_blank"
            rel="noreferrer"
          >
            MIT License
          </a>
          <a href="/sitemap.xml">Sitemap</a>
          <a href="/llms.txt">AI context</a>
        </nav>
      </footer>
    </div>
  );
}

export default WebApp;
