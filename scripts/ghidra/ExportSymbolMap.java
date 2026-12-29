// Clean-room Ghidra headless post-script to export a structured Markdown symbol map.
// Usage: analyzeHeadless <proj_dir> <proj_name> -import <bin> -scriptPath scripts/ghidra \
//        -postScript ExportSymbolMap.java <output_markdown_path>
//
//@category wordexact

import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.FunctionIterator;
import ghidra.program.model.listing.FunctionManager;
import ghidra.program.model.mem.MemoryBlock;
import ghidra.program.model.symbol.ExternalLocation;
import ghidra.program.model.symbol.ExternalManager;
import ghidra.program.model.symbol.Symbol;
import ghidra.program.model.symbol.SymbolTable;

import java.io.BufferedWriter;
import java.io.File;
import java.io.FileWriter;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;

public class ExportSymbolMap extends GhidraScript {

    private static final int MAX_GROUP_ENTRIES = 100;
    private static final int MAX_LIB_FUNCS = 40;
    private static final int TOP_LARGEST_LIMIT = 50;

    private static String escapeMd(String s) {
        if (s == null) {
            return "";
        }
        return s.replace("|", "\\|").replace("\r", "").replace("\n", " ");
    }

    private static boolean matchesAny(String lower, String[] keywords) {
        for (String kw : keywords) {
            if (lower.contains(kw)) {
                return true;
            }
        }
        return false;
    }

    @Override
    protected void run() throws Exception {
        String[] args = getScriptArgs();
        if (args.length < 1) {
            printerr("Usage: ExportSymbolMap.java <output_markdown_path>");
            return;
        }

        File outFile = new File(args[0]);
        File parent = outFile.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }

        FunctionManager fm = currentProgram.getFunctionManager();
        SymbolTable st = currentProgram.getSymbolTable();
        ExternalManager em = currentProgram.getExternalManager();

        List<Function> allFunctions = new ArrayList<>();
        List<Function> namedFunctions = new ArrayList<>();
        int autoNamedCount = 0;

        FunctionIterator fit = fm.getFunctions(true);
        while (fit.hasNext()) {
            Function fn = fit.next();
            allFunctions.add(fn);
            String name = fn.getName();
            if (name.startsWith("FUN_") || name.startsWith("thunk_FUN_")) {
                autoNamedCount++;
            } else {
                namedFunctions.add(fn);
            }
        }

        // Gather external imports grouped by library name.
        Map<String, List<String>> importsByLib = new TreeMap<>();
        int totalExternals = 0;
        for (String libName : em.getExternalLibraryNames()) {
            List<String> funcs = new ArrayList<>();
            var extLocIt = em.getExternalLocations(libName);
            while (extLocIt.hasNext()) {
                ExternalLocation loc = extLocIt.next();
                funcs.add(loc.getLabel());
                totalExternals++;
            }
            Collections.sort(funcs);
            importsByLib.put(libName, funcs);
        }

        // Gather domain-grouped named functions (plus exported/entry-point symbols).
        Map<String, String[]> domains = new LinkedHashMap<>();
        domains.put("Document / `.wpd` / File I/O", new String[]{"wpd", "wpc", "file", "doc", "save", "open", "load", "read", "write", "prefix", "packet"});
        domains.put("Reveal Codes / Token Stream", new String[]{"code", "reveal", "token", "attr", "bold", "italic", "und", "tab", "hrt", "srt"});
        domains.put("Fonts / Metrics / Glyphs", new String[]{"font", "type1", "afm", "pfb", "glyph", "char", "kerning", "metric"});
        domains.put("Layout / Pagination / WPU", new String[]{"page", "line", "wrap", "margin", "wpu", "layout", "justif", "hyphen", "para", "col", "table"});
        domains.put("Printing / PostScript", new String[]{"print", "prs", "postscript", "ps", "spool", "lpr"});
        domains.put("UI / Motif / Xt / X11", new String[]{"motif", "xm", "xt", "x11", "xlib", "widget", "window", "menu", "dialog", "cursor", "draw"});

        Map<String, List<String>> grouped = new LinkedHashMap<>();
        for (String group : domains.keySet()) {
            grouped.put(group, new ArrayList<>());
        }

        for (Function fn : namedFunctions) {
            String lower = fn.getName().toLowerCase(Locale.ROOT);
            long size = fn.getBody().getNumAddresses();
            String entry = String.format("`0x%s` | `%s` | %d | %s",
                fn.getEntryPoint().toString(),
                escapeMd(fn.getName()),
                size,
                escapeMd(fn.getCallingConventionName()));
            for (Map.Entry<String, String[]> d : domains.entrySet()) {
                if (matchesAny(lower, d.getValue())) {
                    grouped.get(d.getKey()).add(entry);
                }
            }
        }

        // Also capture entry-point symbols.
        List<String> entryPoints = new ArrayList<>();
        var epAddrIt = st.getExternalEntryPointIterator();
        while (epAddrIt.hasNext()) {
            var addr = epAddrIt.next();
            Symbol sym = st.getPrimarySymbol(addr);
            String label = sym != null ? sym.getName() : "(unnamed)";
            entryPoints.add(String.format("| `0x%s` | `%s` |", addr.toString(), escapeMd(label)));
        }

        // Sort functions by descending body size for top-50 table.
        List<Function> largest = new ArrayList<>(allFunctions);
        largest.sort(Comparator.comparingLong((Function f) -> f.getBody().getNumAddresses()).reversed());

        try (BufferedWriter w = new BufferedWriter(new FileWriter(outFile))) {
            w.write("# Ghidra Symbol Map — `" + escapeMd(currentProgram.getName()) + "`\n\n");
            w.write("Generated headlessly via `analyzeHeadless` and `scripts/ghidra/ExportSymbolMap.java`.\n");
            w.write("Clean-room metadata summary only (no decompiled proprietary source or binary dumps).\n\n");

            w.write("## Program Summary\n\n");
            w.write("| Property | Value |\n");
            w.write("| --- | --- |\n");
            w.write("| Executable Name | `" + escapeMd(currentProgram.getName()) + "` |\n");
            w.write("| Executable Format | " + escapeMd(currentProgram.getExecutableFormat()) + " |\n");
            w.write("| Language / Arch | `" + escapeMd(currentProgram.getLanguageID().toString()) + "` |\n");
            w.write("| Compiler Spec | `" + escapeMd(currentProgram.getCompilerSpec().getCompilerSpecID().toString()) + "` |\n");
            w.write("| Image Base | `0x" + currentProgram.getImageBase().toString() + "` |\n");
            w.write("| Total Functions | " + allFunctions.size() + " |\n");
            w.write("| Named Functions | " + namedFunctions.size() + " |\n");
            w.write("| Auto-named (`FUN_*` / `thunk_FUN_*`) | " + autoNamedCount + " |\n");
            w.write("| External Libraries | " + importsByLib.size() + " |\n");
            w.write("| External Imported Symbols | " + totalExternals + " |\n");
            w.write("| Entry Point Symbols | " + entryPoints.size() + " |\n\n");

            w.write("## Memory Blocks\n\n");
            w.write("| Name | Start | End | Size (bytes) | Perms | Initialized |\n");
            w.write("| --- | --- | --- | ---: | --- | --- |\n");
            for (MemoryBlock block : currentProgram.getMemory().getBlocks()) {
                String perms = (block.isRead() ? "r" : "-")
                    + (block.isWrite() ? "w" : "-")
                    + (block.isExecute() ? "x" : "-");
                w.write(String.format("| `%s` | `0x%s` | `0x%s` | %d | `%s` | %s |\n",
                    escapeMd(block.getName()),
                    block.getStart().toString(),
                    block.getEnd().toString(),
                    block.getSize(),
                    perms,
                    block.isInitialized() ? "yes" : "no"));
            }
            w.write("\n");

            w.write("## Entry Point / Exported Symbols\n\n");
            if (entryPoints.isEmpty()) {
                w.write("_None reported._\n\n");
            } else {
                w.write("| Address | Symbol |\n");
                w.write("| --- | --- |\n");
                int limit = Math.min(entryPoints.size(), 100);
                for (int i = 0; i < limit; i++) {
                    w.write(entryPoints.get(i) + "\n");
                }
                if (entryPoints.size() > limit) {
                    w.write("\n_Showing first " + limit + " of " + entryPoints.size() + " entry-point symbols._\n");
                }
                w.write("\n");
            }

            w.write("## Imported External Libraries\n\n");
            if (importsByLib.isEmpty()) {
                w.write("_None reported._\n\n");
            } else {
                for (Map.Entry<String, List<String>> entry : importsByLib.entrySet()) {
                    List<String> funcs = entry.getValue();
                    w.write("### `" + escapeMd(entry.getKey()) + "` (" + funcs.size() + " symbols)\n\n");
                    if (!funcs.isEmpty()) {
                        int limit = Math.min(funcs.size(), MAX_LIB_FUNCS);
                        StringBuilder sb = new StringBuilder();
                        for (int i = 0; i < limit; i++) {
                            if (i > 0) sb.append(", ");
                            sb.append('`').append(escapeMd(funcs.get(i))).append('`');
                        }
                        w.write(sb.toString() + "\n");
                        if (funcs.size() > limit) {
                            w.write("\n_...and " + (funcs.size() - limit) + " more._\n");
                        }
                        w.write("\n");
                    }
                }
            }

            w.write("## Named Functions by Domain Keyword\n\n");
            for (Map.Entry<String, List<String>> g : grouped.entrySet()) {
                List<String> items = g.getValue();
                w.write("### " + g.getKey() + " (" + items.size() + " matches)\n\n");
                if (items.isEmpty()) {
                    w.write("_No named function matches (binary may be stripped or rely on shared libraries)._\n\n");
                    continue;
                }
                w.write("| Address | Name | Size (bytes) | Calling Conv |\n");
                w.write("| --- | --- | ---: | --- |\n");
                int limit = Math.min(items.size(), MAX_GROUP_ENTRIES);
                for (int i = 0; i < limit; i++) {
                    w.write("| " + items.get(i) + " |\n");
                }
                if (items.size() > limit) {
                    w.write("\n_Showing first " + limit + " of " + items.size() + " matches._\n");
                }
                w.write("\n");
            }

            w.write("## Top " + TOP_LARGEST_LIMIT + " Largest Functions\n\n");
            w.write("| Rank | Address | Name | Size (bytes) | Params | Calling Conv |\n");
            w.write("| ---: | --- | --- | ---: | ---: | --- |\n");
            int topLimit = Math.min(largest.size(), TOP_LARGEST_LIMIT);
            for (int i = 0; i < topLimit; i++) {
                Function fn = largest.get(i);
                w.write(String.format("| %d | `0x%s` | `%s` | %d | %d | %s |\n",
                    i + 1,
                    fn.getEntryPoint().toString(),
                    escapeMd(fn.getName()),
                    fn.getBody().getNumAddresses(),
                    fn.getParameterCount(),
                    escapeMd(fn.getCallingConventionName())));
            }
            w.write("\n");
        } catch (IOException e) {
            printerr("Failed writing symbol map: " + e.getMessage());
            throw e;
        }

        println("Exported symbol map to: " + outFile.getAbsolutePath());
    }
}
