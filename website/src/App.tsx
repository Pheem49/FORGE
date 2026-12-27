import { useCallback, useEffect, useState } from "react";
import { ArchitectureDiagram } from "./components/ArchitectureDiagram";
import { CodeAndBenchmarks } from "./components/CodeAndBenchmarks";
import { DocsView } from "./components/DocsView";
import { FeaturesAndPlugins } from "./components/FeaturesAndPlugins";
import { Footer } from "./components/Footer";
import { Hero } from "./components/Hero";
import { InstallCard } from "./components/InstallCard";
import { Navbar } from "./components/Navbar";
import { SearchModal } from "./components/SearchModal";

type RouteState =
  | { kind: "home"; section?: string }
  | { kind: "docs"; slug: string }
  | { kind: "releases" };

function parseHash(hash: string): RouteState {
  const clean = hash.replace(/^#/, "") || "/";
  if (clean === "/releases") return { kind: "releases" };
  if (clean.startsWith("/docs/")) {
    const slug = clean.slice("/docs/".length).split("?")[0] || "getting-started";
    return { kind: "docs", slug };
  }
  if (clean === "/docs") return { kind: "docs", slug: "getting-started" };
  if (clean === "/plugins") return { kind: "home", section: "plugins" };
  if (clean === "/benchmarks") return { kind: "home", section: "benchmarks" };
  return { kind: "home" };
}

export function App() {
  const [route, setRoute] = useState<RouteState>(() => parseHash(window.location.hash));
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    const saved = localStorage.getItem("forge-theme");
    return saved === "light" ? "light" : "dark";
  });
  const [searchOpen, setSearchOpen] = useState(false);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("forge-theme", theme);
  }, [theme]);

  // Shared links such as `#/benchmarks` must reach their section on first load too.
  useEffect(() => {
    const initial = parseHash(window.location.hash);
    if (initial.kind === "home" && initial.section) {
      document.getElementById(initial.section)?.scrollIntoView({ behavior: "instant" });
    }
  }, []);

  useEffect(() => {
    const onHashChange = () => {
      const next = parseHash(window.location.hash);
      setRoute(next);
      if (next.kind === "home" && next.section) {
        setTimeout(() => {
          document.getElementById(next.section!)?.scrollIntoView({ behavior: "smooth" });
        }, 20);
      } else {
        window.scrollTo({ top: 0, behavior: "instant" });
      }
    };
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setSearchOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const navigate = useCallback((hash: string) => {
    if (window.location.hash === hash) {
      const parsed = parseHash(hash);
      setRoute(parsed);
      if (parsed.kind === "home" && parsed.section) {
        document.getElementById(parsed.section)?.scrollIntoView({ behavior: "smooth" });
      }
      return;
    }
    window.location.hash = hash;
  }, []);

  const activeRoute =
    route.kind === "docs" ? "docs" : route.kind === "releases" ? "releases" : "home";

  return (
    <>
      <Navbar
        activeRoute={activeRoute}
        theme={theme}
        onToggleTheme={() => setTheme((prev) => (prev === "dark" ? "light" : "dark"))}
        onNavigate={navigate}
        onOpenSearch={() => setSearchOpen(true)}
      />

      <main>
        {route.kind === "home" && (
          <>
            <Hero onNavigate={navigate} />
            <InstallCard />
            <ArchitectureDiagram />
            <CodeAndBenchmarks onNavigate={navigate} />
            <FeaturesAndPlugins onNavigate={navigate} />
          </>
        )}

        {route.kind === "docs" && <DocsView slug={route.slug} onNavigate={navigate} />}

        {route.kind === "releases" && <DocsView slug="releases" onNavigate={navigate} />}
      </main>

      <Footer onNavigate={navigate} />

      <SearchModal
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        onSelect={(slug) => navigate(slug === "releases" ? "#/releases" : `#/docs/${slug}`)}
      />
    </>
  );
}
