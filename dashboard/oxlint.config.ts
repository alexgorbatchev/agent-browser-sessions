import createOxlintConfig from "@alexgorbatchev/typescript-ai-policy/oxlint-config";
import glossaryTool from "./glossary/tool.json" with { type: "json" };

export default createOxlintConfig({
  // Icons beside a text go through IconText or IconSlot, which keep them on its first line.
  jsPlugins: [{ name: "shadcn", specifier: "@alexgorbatchev/shadcn/oxlint" }],
  rules: { "shadcn/icon-text": "error" },
  ignorePatterns: Object.keys(glossaryTool).map((name) => "glossary/" + name),
});
