/* Draws equations in notes. trust:false (the default) keeps links, HTML and images out of LaTeX. */
import katex from "katex";
const macros = () => ({ "\\differentialD": "\\mathrm{d}", "\\exponentialE": "e", "\\imaginaryI": "i", "\\mleft": "\\left", "\\mright": "\\right", "\\placeholder": "\\square" });
const opt = (block: any, output: string) => ({ displayMode: !!block, output, throwOnError: false, strict: "ignore", maxExpand: 300, maxSize: 30, errorColor: "#e03131", macros: macros() });
export const html = (tex: string, block: any) => katex.renderToString(tex, opt(block, "html") as any);
/* for exported pages: browsers draw this without any stylesheet */
export const mathml = (tex: string, block: unknown) => katex.renderToString(tex, opt(block, "mathml") as any);
