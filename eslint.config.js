import tseslint from "typescript-eslint";

// One rule on purpose: screens are built from the shared controls, not from raw HTML ones.
//   Button, Select, TextField, FieldLabel, Form, SearchInput, CodeArea  (src/components/)
// A control that does not exist yet is added there, or one of them is extended.
const RAW_CONTROLS = {
  selector: "JSXOpeningElement[name.name=/^(button|form|input|label|select|textarea)$/]",
  message: "Use Button / Select / TextField (`label`) / FieldLabel / Form / SearchInput from @/components (or extend one) instead of a raw control.",
};

// Its command line is a control of its own (history keys, focus kept by a ref, no field chrome).
const TERMINAL_PROMPT = "src/components/Terminal.tsx";

export default [
  {
    files: ["src/**/*.{ts,tsx}"],
    languageOptions: { parser: tseslint.parser, parserOptions: { ecmaFeatures: { jsx: true } } },
    rules: { "no-restricted-syntax": ["error", RAW_CONTROLS] },
  },
  {
    // The shared controls themselves.
    files: ["src/components/{Button,CodeArea,Form,Select,TextField,SearchInput}.tsx", TERMINAL_PROMPT],
    rules: { "no-restricted-syntax": "off" },
  },
];
