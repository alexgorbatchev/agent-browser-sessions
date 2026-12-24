import createOxfmtConfig from "@alexgorbatchev/typescript-ai-policy/oxfmt-config";
import glossaryTool from "./glossary/tool.json" with { type: "json" };

// The glossary tool stops updating files that were edited here, and it writes the last three itself.
const generated = [...Object.keys(glossaryTool), "tool.json", "seen.json", "site/screens.js"];
export default createOxfmtConfig(() => ({ ignorePatterns: generated.map((name) => "glossary/" + name) }));
