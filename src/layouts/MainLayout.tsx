import { ReactNode, useCallback, useEffect, useState } from "react";
import { NavLink, useLocation } from "react-router-dom";
import { Button } from "@/components/Button";
import { CommandPalette } from "@/components/CommandPalette";

interface Props {
  child: ReactNode;
}

const SunIcon = (
  <svg
    className="w-5 h-5 text-yellow-300"
    fill="currentColor"
    viewBox="0 0 20 20"
  >
    <path
      fillRule="evenodd"
      d="M10 2a1 1 0 011 1v1a1 1 0 11-2 0V3a1 1 0 011-1zm4 8a4 4 0 11-8 0 4 4 0 018 0zm-.464 4.95l.707.707a1 1 0 001.414-1.414l-.707-.707a1 1 0 00-1.414 1.414zm2.12-10.607a1 1 0 010 1.414l-.706.707a1 1 0 11-1.414-1.414l.707-.707a1 1 0 011.414 0zM17 11a1 1 0 100-2h-1a1 1 0 100 2h1zm-7 4a1 1 0 011 1v1a1 1 0 11-2 0v-1a1 1 0 011-1zM5.05 6.464A1 1 0 106.465 5.05l-.708-.707a1 1 0 00-1.414 1.414l.707.707zm1.414 8.486l-.707.707a1 1 0 01-1.414-1.414l.707-.707a1 1 0 011.414 1.414zM4 11a1 1 0 100-2H3a1 1 0 000 2h1z"
      clipRule="evenodd"
    />
  </svg>
);

const MoonIcon = (
  <svg
    className="w-5 h-5 text-taupe-300"
    fill="currentColor"
    viewBox="0 0 20 20"
  >
    <path d="M17.293 13.293A8 8 0 016.707 2.707a8.001 8.001 0 1010.586 10.586z" />
  </svg>
);

export function MainLayout({ child }: Props) {
  const [dark, setDark] = useState(() => {
    if (typeof window !== "undefined") {
      return window.matchMedia("(prefers-color-scheme: dark)").matches;
    }
    return false;
  });

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const toggleTheme = useCallback(() => setDark((now) => !now), []);

  // A cluster's tables need the room; the other pages keep their narrow column.
  const wide = useLocation().pathname.startsWith("/clusters/");
  const width = wide ? "max-w-[1500px]" : "max-w-5xl";

  return (
    <div className="min-h-screen light-bg">
      <CommandPalette onToggleTheme={toggleTheme} />
      <header className="glass sticky top-0 z-50">
        <div className={`${width} mx-auto px-6 py-4 flex items-center justify-between`}>
          <div className="flex items-center gap-5">
            <div className="flex items-center gap-3">
              <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-indigo-500 to-purple-600 flex items-center justify-center shadow-lg">
                <svg
                  className="w-6 h-6 text-white"
                  fill="none"
                  stroke="currentColor"
                  viewBox="0 0 24 24"
                >
                  <path
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    strokeWidth={2}
                    d="M5 12h14M5 12a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v4a2 2 0 01-2 2M5 12a2 2 0 00-2 2v4a2 2 0 002 2h14a2 2 0 002-2v-4a2 2 0 00-2-2m-2-4h.01M17 16h.01"
                  />
                </svg>
              </div>
              <h1 className="text-xl font-bold text-gray-800 dark:text-white">
                Deployment
              </h1>
            </div>
            <nav className="flex items-center gap-1">
              <NavLink
                to="/servers"
                className={({ isActive }) =>
                  `px-3 py-1.5 rounded-lg text-sm font-medium transition-colors ${
                    isActive
                      ? "bg-indigo-600 text-white"
                      : "text-gray-600 dark:text-gray-300 hover:bg-white/20"
                  }`
                }
              >
                Servers
              </NavLink>
              <NavLink
                to="/clusters"
                className={({ isActive }) =>
                  `px-3 py-1.5 rounded-lg text-sm font-medium transition-colors ${
                    isActive
                      ? "bg-indigo-600 text-white"
                      : "text-gray-600 dark:text-gray-300 hover:bg-white/20"
                  }`
                }
              >
                Clusters
              </NavLink>
              <NavLink
                to="/dns"
                className={({ isActive }) =>
                  `px-3 py-1.5 rounded-lg text-sm font-medium transition-colors ${
                    isActive
                      ? "bg-indigo-600 text-white"
                      : "text-gray-600 dark:text-gray-300 hover:bg-white/20"
                  }`
                }
              >
                DNS
              </NavLink>
              <NavLink
                to="/git"
                className={({ isActive }) =>
                  `px-3 py-1.5 rounded-lg text-sm font-medium transition-colors ${
                    isActive
                      ? "bg-indigo-600 text-white"
                      : "text-gray-600 dark:text-gray-300 hover:bg-white/20"
                  }`
                }
              >
                Git
              </NavLink>
            </nav>
          </div>
          <Button
            variant="secondary"
            size="icon"
            icon={dark ? SunIcon : MoonIcon}
            onClick={toggleTheme}
            title={dark ? "Switch to light mode" : "Switch to dark mode"}
            className="hover:scale-105"
          />
        </div>
      </header>

      <main className={`${width} mx-auto px-6 py-8`}>{child}</main>
    </div>
  );
}
