import fs from "node:fs";
import path from "node:path";
import * as ts from "typescript";
import * as tstl from "typescript-to-lua";

function fail(msg) {
  console.error(`lumen-transpile: ${msg}`);
  process.exit(1);
}

const [, , projectDirArg, modId] = process.argv;
if (!projectDirArg || !modId) {
  fail("usage: transpile.mjs <project_dir> <mod_id>");
}

const projectDir = path.resolve(projectDirArg);
const srcDir = fs.existsSync(path.join(projectDir, "ts"))
  ? path.join(projectDir, "ts")
  : path.join(projectDir, "src");
const outDir = path.join(projectDir, "data", modId, "lumen");
const tsconfigPath = path.join(projectDir, "tsconfig.json");

if (!fs.existsSync(srcDir)) {
  fail(`missing ts/ directory at ${path.join(projectDir, "ts")}`);
}
if (!fs.existsSync(tsconfigPath)) {
  fail(`missing tsconfig.json at ${tsconfigPath}`);
}

// Preserve hand-authored .luau/.lua modules (no matching .ts/.tsx counterpart) and register
// their module names in `noResolvePaths` so TS `require("my_luau_mod")` works in hybrid mods!
const handWrittenLuauModules = [];
if (fs.existsSync(outDir)) {
  const scanManagedScripts = (dir) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        scanManagedScripts(full);
      } else if (ent.name.endsWith(".luau") || ent.name.endsWith(".lua")) {
        const relPosix = path.relative(outDir, full).replaceAll("\\", "/");
        const relNoExt = relPosix.replace(/\.(luau|lua)$/, "");
        const hasTsCounterpart =
          fs.existsSync(path.join(srcDir, relNoExt + ".ts")) ||
          fs.existsSync(path.join(srcDir, relNoExt + ".tsx")) ||
          ent.name === "lualib_bundle.luau";
        if (hasTsCounterpart) {
          fs.unlinkSync(full);
        } else {
          handWrittenLuauModules.push(relNoExt);
          if (relNoExt.includes("/")) {
            handWrittenLuauModules.push(relNoExt.replaceAll("/", "."));
          }
        }
      }
    }
  };
  scanManagedScripts(outDir);
}
fs.mkdirSync(outDir, { recursive: true });

const optionsToExtend = {
  rootDir: srcDir,
  outDir,
  noEmit: false,
  luaTarget: tstl.LuaTarget.Luau,
  extension: ".luau",
  luaLibImport: tstl.LuaLibImportKind.RequireMinimal,
  noImplicitGlobalVariables: true,
  noImplicitSelf: true,
  noHeader: true,
  noResolvePaths: handWrittenLuauModules,
};

const parsed = tstl.parseConfigFileWithSystem(tsconfigPath, optionsToExtend, ts.sys);
if (parsed.errors && parsed.errors.length > 0) {
  const host = ts.createCompilerHost(parsed.options);
  console.error(ts.formatDiagnosticsWithColorAndContext(parsed.errors, host));
  const hasErrors = parsed.errors.some((d) => d.category === ts.DiagnosticCategory.Error);
  if (hasErrors) {
    process.exit(1);
  }
}

const emittedFiles = [];
const result = tstl.transpileProject(tsconfigPath, optionsToExtend, (fileName, data) => {
  const absTarget = path.resolve(fileName);
  const absOut = path.resolve(outDir);
  if (absTarget !== absOut && !absTarget.startsWith(absOut + path.sep)) {
    fail(`refusing to write outside ${outDir}: ${fileName}`);
  }
  const normalized = data.replace(/\r\n/g, "\n");
  fs.mkdirSync(path.dirname(absTarget), { recursive: true });
  fs.writeFileSync(absTarget, normalized, "utf8");
  emittedFiles.push(path.relative(projectDir, absTarget).replaceAll("\\", "/"));
});

const allDiagnostics = [...(result.diagnostics ?? [])];
if (allDiagnostics.length > 0) {
  const host = ts.createCompilerHost(parsed.options);
  console.error(ts.formatDiagnosticsWithColorAndContext(allDiagnostics, host));
  const hasErrors = allDiagnostics.some((d) => d.category === ts.DiagnosticCategory.Error);
  if (hasErrors) {
    process.exit(1);
  }
}

console.log(JSON.stringify({ ok: true, files: emittedFiles }));
