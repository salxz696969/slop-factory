import { defineConfig } from "vite-plus";

export default defineConfig({
  staged: {
    // In order, so lint reads the formatted file.
    "*": ["vp fmt --no-error-on-unmatched-pattern"],
    "*.{js,mjs,cjs,ts}": ["vp lint --no-error-on-unmatched-pattern"],
  },
  fmt: {
    ignorePatterns: [
      // Macroscope requires one glob per line; Markdown formatting corrupts it.
      ".macroscope/ignore.md",
      "node_modules",
      "pnpm-lock.yaml",
      "*.icon/**",
    ],
    sortPackageJson: {},
    overrides: [
      {
        files: [".devcontainer/devcontainer.json"],
        options: { trailingComma: "none" },
      },
    ],
  },
  lint: {
    plugins: ["eslint", "oxc", "unicorn", "typescript"],
    // A rule is an error or it is off: warnings fail nothing, so nobody fixes them.
    categories: { correctness: "error", suspicious: "error", perf: "error" },
    rules: {
      "eslint/no-await-in-loop": "off",
      "eslint/no-control-regex": "off",
      "eslint/no-shadow": "off",
      "eslint/no-underscore-dangle": "off",
      "eslint/no-unmodified-loop-condition": "off",
      "eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_", caughtErrorsIgnorePattern: "^_" },
      ],
      "oxc/no-map-spread": "off",
      "unicorn/consistent-function-scoping": "off",
      "unicorn/no-array-reverse": "off",
      "unicorn/no-array-sort": "off",
      "unicorn/no-new-array": "off",
      "unicorn/prefer-add-event-listener": "off",
      "unicorn/prefer-array-find": "off",
      "unicorn/prefer-set-has": "off",
      "unicorn/prefer-string-starts-ends-with": "off",
    },
  },
});
