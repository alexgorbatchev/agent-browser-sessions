import createOxlintConfig from "@alexgorbatchev/typescript-ai-policy/oxlint-config";
import glossaryTool from "./glossary/tool.json" with { type: "json" };

export default createOxlintConfig({ ignorePatterns: Object.keys(glossaryTool).map((name) => "glossary/" + name) });
