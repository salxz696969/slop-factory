import { describe, expect, it, vi } from "vite-plus/test";

describe("dark only", () => {
  it("ignores a saved light or system choice", async () => {
    localStorage.setItem("t3code:theme", "light");
    localStorage.setItem("t3code:theme-appearance-mode", "light");
    document.documentElement.classList.remove("dark");
    vi.resetModules();
    const theme = await import("./useTheme");
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(theme.getRenderedAppearance()).toBe("dark");

    theme.setAppearanceMode("system");
    expect(theme.getRenderedAppearance()).toBe("dark");
    localStorage.clear();
  });
});
