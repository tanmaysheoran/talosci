import React, { createContext, useContext, useEffect, useState } from "react";
import { loadSavedTheme, saveTheme, THEMES, type ThemeId, type ThemeSpec } from "../themes";

interface ThemeContextValue {
  themeId: ThemeId;
  theme: ThemeSpec;
  setThemeId: (id: ThemeId) => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export const ThemeProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [themeId, setThemeId] = useState<ThemeId>(() => loadSavedTheme());
  const theme = THEMES[themeId];

  useEffect(() => {
    document.documentElement.dataset.theme = themeId;
    saveTheme(themeId);
    const metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      const surface = getComputedStyle(document.documentElement)
        .getPropertyValue("--bg-surface")
        .trim();
      if (surface) metaTheme.setAttribute("content", surface);
    }
  }, [themeId, theme.isLight]);

  return (
    <ThemeContext.Provider value={{ themeId, theme, setThemeId }}>
      {children}
    </ThemeContext.Provider>
  );
};

export function useTheme(): ThemeContextValue {
  const context = useContext(ThemeContext);
  if (!context) throw new Error("ThemeProvider is missing.");
  return context;
}
