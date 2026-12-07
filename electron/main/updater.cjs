const fs = require("node:fs");
const fsp = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { execFile, spawn: defaultSpawn } = require("node:child_process");
const { finished } = require("node:stream/promises");
const { promisify } = require("node:util");
const { DEFAULT_PERSON_AI_SERVER_BASE_URL } = require("./helpers.cjs");

const PRODUCT_CODE = "tron";
const UPDATE_STATUS_EVENT = "update:status-changed";
const UPDATE_HELPER_READY = "TRON_UPDATE_HELPER_READY";
const UPDATE_HELPER_READY_TIMEOUT_MS = 30000;
const execFileAsync = promisify(execFile);

const OS_TYPES = Object.freeze({
  WINDOWS_AMD64: 120,
  WINDOWS_ARM64: 130,
  MACOS_INTEL: 220,
  MACOS_SILICON: 230,
  LINUX_AMD64: 320,
  LINUX_ARM64: 330,
  WSL_AMD64: 610,
  WSL_ARM64: 620,
  /** @deprecated 32-bit Windows packages are no longer published. */
  WINDOWS_X86: 110,
  /** @deprecated 32-bit Linux packages are no longer published. */
  LINUX_X86: 310,
  /** @deprecated Use WINDOWS_AMD64. */
  WINDOWS_X64: 120,
  /** @deprecated Use MACOS_INTEL. */
  MACOS_X64: 220,
  /** @deprecated Use MACOS_SILICON. */
  MACOS_ARM64: 230,
  /** @deprecated Use LINUX_AMD64. */
  LINUX_X64: 320,
  GENERIC: 0
});

const UPDATE_TYPES = new Set([
  "idle",
  "checking",
  "upToDate",
  "updateAvailable",
  "downloading",
  "downloaded",
  "installing",
  "error"
]);

function currentOsType(platformName = process.platform, archName = process.arch) {
  if (platformName === "win32") {
    if (archName === "x64") return OS_TYPES.WINDOWS_AMD64;
    if (archName === "arm64") return OS_TYPES.WINDOWS_ARM64;
    if (archName === "ia32") return OS_TYPES.WINDOWS_X86;
  }

  if (platformName === "darwin") {
    if (archName === "x64") return OS_TYPES.MACOS_INTEL;
    if (archName === "arm64") return OS_TYPES.MACOS_SILICON;
  }

  if (platformName === "linux") {
    if (archName === "x64") return OS_TYPES.LINUX_AMD64;
    if (archName === "arm64") return OS_TYPES.LINUX_ARM64;
    if (archName === "ia32") return OS_TYPES.LINUX_X86;
  }

  return OS_TYPES.GENERIC;
}

function versionSegments(value) {
  return String(value || "")
    .trim()
    .replace(/^[vV]/, "")
    .split(".")
    .map((segment) => {
      const digits = segment.match(/^\d+/)?.[0];
      return digits ? Number.parseInt(digits, 10) : 0;
    });
}

function compareVersions(left, right) {
  const leftSegments = versionSegments(left);
  const rightSegments = versionSegments(right);
  const length = Math.max(leftSegments.length, rightSegments.length);

  for (let index = 0; index < length; index += 1) {
    const leftValue = leftSegments[index] ?? 0;
    const rightValue = rightSegments[index] ?? 0;
    if (leftValue !== rightValue) {
      return leftValue > rightValue ? 1 : -1;
    }
  }

  return 0;
}

function normalizeVersion(value) {
  const version = String(value || "").trim().replace(/^[vV]/, "");
  if (!version || !/^\d+(?:\.\d+)*(?:[-+][0-9A-Za-z.-]+)?$/.test(version)) {
    return "";
  }
  return version;
}

function normalizeBaseUrl(value) {
  const raw = String(value || "").trim();
  if (!raw) {
    throw new Error("TRON_VERSION_SERVER_URL is not configured");
  }

  const url = new URL(raw);
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error("TRON_VERSION_SERVER_URL must use http or https");
  }

  url.pathname = url.pathname.replace(/\/+$/, "");
  if (url.pathname.endsWith("/api/v1")) {
    url.pathname = url.pathname.slice(0, -"/api/v1".length);
  }
  return url;
}

function buildApiUrl(baseUrl, suffix) {
  const url = normalizeBaseUrl(baseUrl);
  const basePath = url.pathname.replace(/\/+$/, "");
  const [pathname, query] = String(suffix || "").split("?", 2);
  url.pathname = `${basePath}/api/v1${pathname}`;
  url.search = query ? `?${query}` : "";
  return url;
}

function readResponseError(response, body, operation) {
  const message = body && typeof body.message === "string" ? body.message : `${operation} failed with HTTP ${response.status}`;
  const error = new Error(message);
  error.status = response.status;
  error.code = body && (typeof body.code === "string" || typeof body.code === "number") ? String(body.code) : undefined;
  return error;
}

function unwrapApiData(body, response, operation) {
  if (!body || typeof body !== "object" || Array.isArray(body)) {
    return body;
  }

  if (!("code" in body) || !("data" in body)) {
    return body;
  }

  const code = body.code;
  const success = code === 0 || code === 200 || code === "0" || code === "200" || code === "SUCCESS";
  if (!success) {
    throw readResponseError(response, body, operation);
  }
  return body.data;
}

async function readJsonResponse(response, operation) {
  const body = await response.json().catch(() => null);
  if (!response.ok) {
    throw readResponseError(response, body, operation);
  }
  return unwrapApiData(body, response, operation);
}

function sanitizeFileName(value) {
  const fileName = path.basename(String(value || "")).replace(/[\u0000-\u001f]/g, "").trim();
  return fileName && fileName !== "." && fileName !== ".." ? fileName : "";
}

function installerExtension(platformName) {
  if (platformName === "win32") return ".exe";
  if (platformName === "darwin") return ".dmg";
  return ".AppImage";
}

function resolveInstallerFileName(packageInfo, version, platformName) {
  const expectedExtension = installerExtension(platformName);
  const configuredName = sanitizeFileName(packageInfo?.file_name ?? packageInfo?.fileName);
  const extensions = platformName === "linux" ? [".appimage", ".deb", ".rpm"] : [expectedExtension.toLowerCase()];
  if (configuredName && extensions.some((extension) => configuredName.toLowerCase().endsWith(extension))) {
    return configuredName;
  }
  return `Tron_${version}${expectedExtension}`;
}

function packageId(packageInfo) {
  return String(packageInfo?.id ?? packageInfo?.package_id ?? packageInfo?.packageId ?? "").trim();
}

function packageFileName(packageInfo) {
  return String(packageInfo?.file_name ?? packageInfo?.fileName ?? "").trim();
}

function selectPackage(packages, osType, extension = "") {
  const candidates = packages.filter((item) => Number(item?.os_type ?? item?.osType) === osType && packageId(item));
  if (!extension) return candidates[0] ?? null;
  return candidates.find((item) => packageFileName(item).toLowerCase().endsWith(extension)) ?? null;
}

async function installedLinuxPackageExtension(execPath, env = process.env) {
  const appImage = String(env?.APPIMAGE || "").trim();
  if (appImage.toLowerCase().endsWith(".appimage") || String(execPath).toLowerCase().endsWith(".appimage")) return ".appimage";

  const paths = [String(execPath || "")];
  try { paths.push(fs.realpathSync.native(execPath)); } catch (_) { /* Package databases accept the launcher path on most installs. */ }
  for (const candidate of new Set(paths.filter(Boolean))) {
    try {
      await execFileAsync("dpkg-query", ["--search", candidate], { timeout: 5000, windowsHide: true });
      return ".deb";
    } catch (_) { /* Not managed by dpkg. */ }
    try {
      await execFileAsync("rpm", ["--query", "--file", candidate], { timeout: 5000, windowsHide: true });
      return ".rpm";
    } catch (_) { /* Not managed by rpm. */ }
  }
  return "";
}

function describeError(error) {
  if (error instanceof Error && error.message) return error.message;
  return String(error || "unknown error");
}

function describeErrorDetails(error) {
  if (!(error instanceof Error)) return describeError(error);
  const details = [error.name, error.message];
  for (const key of ["code", "errno", "syscall", "path"]) {
    if (error[key] !== undefined && error[key] !== null && error[key] !== "") {
      details.push(`${key}=${error[key]}`);
    }
  }
  if (error.stack) details.push(`stack=${error.stack.replace(/[\r\n]+/g, " | ")}`);
  return details.join("; ");
}

function cloneStatus(status) {
  return { ...status };
}

function defaultDataDir() {
  return path.join(os.homedir(), ".tron");
}

function defaultUpdaterLogPath(dataDir) {
  return path.join(dataDir, "logs", "tron-updater.log");
}

async function writeLog(logPath, message) {
  try {
    await fsp.mkdir(path.dirname(logPath), { recursive: true });
    await fsp.appendFile(logPath, `${new Date().toISOString()} ${message}\n`, "utf8");
  } catch (_error) {
    // Logging must never prevent the update helper from completing.
  }
}

async function waitForLauncherExit(input = process.stdin, parentPid, onProgress = null) {
  if (parentPid !== undefined) {
    if (!Number.isSafeInteger(parentPid) || parentPid <= 0 || parentPid === process.pid) throw new Error("invalid update launcher PID");
    const startedAt = Date.now();
    const deadline = Date.now() + 120000;
    let nextProgressAt = startedAt + 10000;
    await onProgress?.(`waiting for launcher process ${parentPid} to exit`);
    while (true) {
      try { process.kill(parentPid, 0); }
      catch (error) {
        if (error.code === "ESRCH") {
          await onProgress?.(`launcher process ${parentPid} exited after ${Date.now() - startedAt}ms`);
          return;
        }
        throw error;
      }
      if (Date.now() >= deadline) {
        await onProgress?.(`launcher process ${parentPid} remained active for ${Date.now() - startedAt}ms; giving up`);
        throw new Error("timed out waiting for the update launcher to exit");
      }
      if (Date.now() >= nextProgressAt) {
        await onProgress?.(`launcher process ${parentPid} is still active after ${Date.now() - startedAt}ms`);
        nextProgressAt += 10000;
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  if (!input || typeof input.once !== "function" || input.readableEnded || input.destroyed) return;
  await onProgress?.("waiting for update launcher input stream to close");
  await new Promise((resolve) => {
    const done = () => {
      input.removeListener("end", done);
      input.removeListener("close", done);
      resolve();
    };
    input.once("end", done);
    input.once("close", done);
    if (typeof input.resume === "function") input.resume();
  });
  await onProgress?.("update launcher input stream closed");
}

function waitForSpawn(child) {
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      child.removeListener("spawn", spawned);
      child.removeListener("error", failed);
    };
    const spawned = () => { cleanup(); resolve(); };
    const failed = (error) => { cleanup(); reject(error); };
    child.once("spawn", spawned);
    child.once("error", failed);
  });
}

function waitForChildExit(child) {
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      child.removeListener("error", failed);
      child.removeListener("close", closed);
    };
    const closed = (code, signal) => {
      cleanup();
      if (code === 0) resolve({ code, signal });
      else reject(new Error(`update installer exited with code ${code}${signal ? ` (${signal})` : ""}`));
    };
    const failed = (error) => { cleanup(); reject(error); };
    child.once("error", failed);
    child.once("close", closed);
  });
}

function waitForHelperReady(child) {
  return new Promise((resolve, reject) => {
    let output = "", errors = "";
    const timer = setTimeout(() => done(new Error("update helper readiness timed out")), UPDATE_HELPER_READY_TIMEOUT_MS);
    const stdout = (chunk) => {
      output += chunk.toString();
      const normalized = output.replace(/\r\n/g, "\n");
      if (normalized.includes(`${UPDATE_HELPER_READY}\n`)) done();
      else if (output.length > 4096) done(new Error("invalid update helper response"));
    };
    const stderr = (chunk) => { if (errors.length < 4096) errors += chunk.toString(); };
    const exited = (code) => done(new Error(errors.trim() || `update helper exited before ready (${code})`));
    const failed = (error) => done(error);
    const done = (error) => {
      clearTimeout(timer);
      child.stdout?.removeListener("data", stdout);
      child.stderr?.removeListener("data", stderr);
      child.removeListener("error", failed);
      child.removeListener("exit", exited);
      error ? reject(error) : resolve();
    };
    child.stdout?.on("data", stdout);
    child.stderr?.on("data", stderr);
    child.once("error", failed);
    child.once("exit", exited);
  });
}

function isWindowsSubPath(candidatePath, parentDir) {
  const rawCandidate = String(candidatePath || "").trim();
  const rawParent = String(parentDir || "").trim();
  if (!rawCandidate || !rawParent) return false;
  const resolvedCandidate = path.win32.resolve(rawCandidate);
  const resolvedParent = path.win32.resolve(rawParent);
  const relative = path.win32.relative(resolvedParent.toLowerCase(), resolvedCandidate.toLowerCase());
  return relative === "" || (!relative.startsWith("..") && !path.win32.isAbsolute(relative));
}

function resolveWindowsPowerShellPath(env = process.env) {
  const systemRoot = String(env?.SystemRoot || env?.WINDIR || "C:\\Windows").trim() || "C:\\Windows";
  const candidate = path.win32.join(systemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
  if (process.platform === "win32" && !fs.existsSync(candidate)) {
    return "powershell.exe";
  }
  return candidate;
}

function psSingleQuote(value) {
  return `'${String(value ?? "").replace(/'/g, "''")}'`;
}

function encodePowerShellCommand(script) {
  return Buffer.from(String(script || ""), "utf16le").toString("base64");
}

function resolveWindowsStagingRoot(tempDir, installDir, env = process.env) {
  const candidates = [
    tempDir,
    env?.TEMP,
    env?.TMP,
    env?.LOCALAPPDATA ? path.win32.join(env.LOCALAPPDATA, "Temp") : "",
    os.tmpdir()
  ].map((value) => String(value || "").trim()).filter(Boolean);
  return candidates.find((candidate) => !isWindowsSubPath(candidate, installDir)) ?? candidates[0];
}

function resolveWindowsExecutablePath(installDir, executableName) {
  const candidates = [];
  if (executableName) candidates.push(path.win32.join(installDir, executableName));
  for (const fallback of ["tron.exe", "Tron.exe"]) {
    const candidate = path.win32.join(installDir, fallback);
    if (!candidates.includes(candidate)) candidates.push(candidate);
  }
  return candidates.find((candidate) => fs.existsSync(candidate)) ?? candidates[0];
}

function buildWindowsUpdateScript({
  installerPath,
  sourceInstallerPath,
  logPath,
  installDir,
  executableName,
  parentPid,
  workingDir
}) {
  // The helper and staged installer must run from outside $installDir so
  // electron-builder's NSIS CHECK_APP_RUNNING macro does not kill them or fail
  // on locked files inside the installation directory.
  return [
    "$ErrorActionPreference = 'Stop'",
    `$installerPath = ${psSingleQuote(installerPath)}`,
    `$sourceInstallerPath = ${psSingleQuote(sourceInstallerPath || "")}`,
    `$logPath = ${psSingleQuote(logPath)}`,
    `$installDir = ${psSingleQuote(installDir)}`,
    `$executableName = ${psSingleQuote(executableName || "tron.exe")}`,
    `$workingDir = ${psSingleQuote(workingDir || os.tmpdir())}`,
    `$parentPid = ${Number(parentPid)}`,
    `$readyToken = ${psSingleQuote(UPDATE_HELPER_READY)}`,
    "$utf8NoBom = New-Object System.Text.UTF8Encoding($false)",
    "function Write-UpdaterLog([string]$message) {",
    "  try {",
    "    $dir = [System.IO.Path]::GetDirectoryName($logPath)",
    "    if ($dir -and -not (Test-Path -LiteralPath $dir)) {",
    "      $null = New-Item -ItemType Directory -Path $dir -Force",
    "    }",
    "    $line = \"$([DateTimeOffset]::UtcNow.ToString('o')) $message$([Environment]::NewLine)\"",
    "    [System.IO.File]::AppendAllText($logPath, $line, $utf8NoBom)",
    "  } catch {}",
    "}",
    "try {",
    "  Write-UpdaterLog \"update helper started: pid=$PID; launcherPid=$parentPid; installer=$installerPath; installDir=$installDir\"",
    "  [Console]::Out.Write(\"$readyToken`n\")",
    "  [Console]::Out.Flush()",
    "  Write-UpdaterLog 'update helper reported ready to launcher'",
    "  $startedAt = Get-Date",
    "  $deadline = $startedAt.AddSeconds(120)",
    "  $nextProgressAt = $startedAt.AddSeconds(10)",
    "  Write-UpdaterLog \"update helper: waiting for launcher process $parentPid to exit\"",
    "  $parentProc = Get-Process -Id $parentPid -ErrorAction SilentlyContinue",
    "  if (-not $parentProc) {",
    "    Write-UpdaterLog \"update helper: launcher process $parentPid already exited\"",
    "  } else {",
    "    while (-not $parentProc.WaitForExit(100)) {",
    "      $now = Get-Date",
    "      if ($now -ge $deadline) {",
    "        $elapsedMs = [int]($now - $startedAt).TotalMilliseconds",
    "        Write-UpdaterLog \"update helper: launcher process $parentPid remained active for ${elapsedMs}ms; giving up\"",
    "        exit 1",
    "      }",
    "      if ($now -ge $nextProgressAt) {",
    "        $elapsedMs = [int]($now - $startedAt).TotalMilliseconds",
    "        Write-UpdaterLog \"update helper: launcher process $parentPid is still active after ${elapsedMs}ms\"",
    "        $nextProgressAt = $nextProgressAt.AddSeconds(10)",
    "      }",
    "    }",
    "    $elapsedMs = [int]((Get-Date) - $startedAt).TotalMilliseconds",
    "    Write-UpdaterLog \"update helper: launcher process $parentPid exited after ${elapsedMs}ms\"",
    "  }",
    "  $normalizedInstallDir = $installDir.TrimEnd('\\', '/') + '\\'",
    "  $childDeadline = (Get-Date).AddSeconds(10)",
    "  while ((Get-Date) -lt $childDeadline) {",
    "    try {",
    "      $remaining = @(Get-Process -ErrorAction SilentlyContinue | Where-Object {",
    "        try { $_.Path -and $_.Path.StartsWith($normalizedInstallDir, [System.StringComparison]::OrdinalIgnoreCase) } catch { $false }",
    "      })",
    "      if ($remaining.Count -eq 0) { break }",
    "    } catch {",
    "      break",
    "    }",
    "    Start-Sleep -Milliseconds 200",
    "  }",
    "  # NSIS requires /D= to be last and unquoted even when installDir contains spaces.",
    "  $installerArgs = \"--updated /S /D=$installDir\"",
    "  Write-UpdaterLog \"update helper starting NSIS installer: $installerPath; args=$installerArgs; cwd=$workingDir\"",
    "  $installerProc = Start-Process -FilePath $installerPath -ArgumentList $installerArgs -WorkingDirectory $workingDir -WindowStyle Hidden -PassThru -Wait",
    "  if (-not $installerProc) {",
    "    Write-UpdaterLog 'update helper failed: NSIS installer returned no process handle'",
    "    exit 1",
    "  }",
    "  if (-not $installerProc.HasExited) { $installerProc.WaitForExit() }",
    "  $exitCode = $installerProc.ExitCode",
    "  Write-UpdaterLog \"update helper NSIS installer exited: code=$exitCode\"",
    "  if ($null -ne $exitCode -and $exitCode -ne 0) {",
    "    exit 1",
    "  }",
    "  $candidates = @()",
    "  if ($executableName) { $candidates += (Join-Path $installDir $executableName) }",
    "  foreach ($fallback in @('tron.exe', 'Tron.exe')) {",
    "    $candidate = Join-Path $installDir $fallback",
    "    if ($candidates -notcontains $candidate) { $candidates += $candidate }",
    "  }",
    "  $executablePath = $candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1",
    "  if (-not $executablePath) {",
    "    Write-UpdaterLog \"update helper failed: updated executable not found in $installDir\"",
    "    exit 1",
    "  }",
    "  Write-UpdaterLog \"update helper launching updated app: $executablePath\"",
    "  $appProc = Start-Process -FilePath $executablePath -ArgumentList '--updated' -WorkingDirectory $installDir -PassThru",
    "  $launchedPid = if ($appProc) { $appProc.Id } else { 'unknown' }",
    "  Write-UpdaterLog \"update helper installed and launched app: pid=$launchedPid; executable=$executablePath\"",
    "  if ($sourceInstallerPath -and ($sourceInstallerPath -ne $installerPath) -and (Test-Path -LiteralPath $sourceInstallerPath)) {",
    "    try { Remove-Item -LiteralPath $sourceInstallerPath -Force -ErrorAction SilentlyContinue } catch {}",
    "  }",
    "  exit 0",
    "} catch {",
    "  Write-UpdaterLog \"update helper failed: $($_.Exception.GetType().FullName); $($_.Exception.Message)\"",
    "  exit 1",
    "} finally {",
    "  if ($installerPath -and ($installerPath -ne $sourceInstallerPath) -and (Test-Path -LiteralPath $installerPath)) {",
    "    try {",
    "      Remove-Item -LiteralPath $installerPath -Force -ErrorAction SilentlyContinue",
    "      $parentDir = [System.IO.Path]::GetDirectoryName($installerPath)",
    "      if ($parentDir -and ([System.IO.Path]::GetFileName($parentDir) -like 'tron-update-*')) {",
    "        Remove-Item -LiteralPath $parentDir -Force -ErrorAction SilentlyContinue",
    "      }",
    "    } catch {}",
    "  }",
    "}"
  ].join("\n");
}

function waitForWriterDrain(writer) {
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      writer.removeListener("drain", onDrain);
      writer.removeListener("error", onError);
    };
    const onDrain = () => {
      cleanup();
      resolve();
    };
    const onError = (error) => {
      cleanup();
      reject(error);
    };

    writer.once("drain", onDrain);
    writer.once("error", onError);
  });
}

async function runApplyUpdate(installerPath, options = {}) {
  const platformName = options.platformName ?? process.platform;
  const spawnImpl = options.spawnImpl ?? defaultSpawn;
  const input = options.input ?? process.stdin;
  const logPath = options.logPath ?? defaultUpdaterLogPath(defaultDataDir());
  const filePath = String(installerPath || "");

  if (!filePath) {
    await writeLog(logPath, "update helper: installer path is missing");
    return 1;
  }

  try {
    await writeLog(logPath, `update helper started: pid=${process.pid}; launcherPid=${options.parentPid ?? "none"}; installer=${filePath}`);
    options.onReady?.();
    await writeLog(logPath, "update helper reported ready to launcher");
    await waitForLauncherExit(input, options.parentPid, (message) => writeLog(logPath, `update helper: ${message}`));

    if (platformName !== "win32") {
      await writeLog(logPath, `update helper does not support platform ${platformName}`);
      return 1;
    }

    const args = ["--updated", "/S"];
    if (options.installDir) {
      if (!path.win32.isAbsolute(options.installDir)) throw new Error("invalid update installation directory");
      // NSIS consumes everything after /D= as the directory; keep it last.
      args.push(`/D=${options.installDir}`);
    }
    await writeLog(logPath, `update helper starting NSIS installer: ${filePath}; args=${JSON.stringify(args)}; cwd=${os.tmpdir()}`);
    const child = spawnImpl(filePath, args, {
      detached: false,
      stdio: "ignore",
      windowsHide: true,
      cwd: os.tmpdir()
    });
    const installerExit = waitForChildExit(child);
    await waitForSpawn(child);
    await writeLog(logPath, `update helper spawned NSIS installer: pid=${child.pid ?? "unknown"}`);
    const installerResult = await installerExit;
    await writeLog(logPath, `update helper NSIS installer exited successfully: code=${installerResult.code}; signal=${installerResult.signal ?? "none"}`);
    const executablePath = resolveWindowsExecutablePath(options.installDir, options.executableName);
    if (!options.installDir || !path.win32.isAbsolute(options.installDir)) throw new Error("invalid update installation directory");
    await writeLog(logPath, `update helper launching updated app: ${executablePath}`);
    const app = spawnImpl(executablePath, ["--updated"], {
      detached: true,
      stdio: "ignore",
      windowsHide: false,
      cwd: options.installDir
    });
    await waitForSpawn(app);
    app.unref?.();
    await writeLog(logPath, `update helper installed and launched app: pid=${app.pid ?? "unknown"}; executable=${executablePath}`);
    return 0;
  } catch (error) {
    await writeLog(logPath, `update helper failed: ${describeErrorDetails(error)}`);
    return 1;
  }
}

class Updater {
  constructor(options = {}) {
    this.dataDir = options.dataDir ?? defaultDataDir();
    this.getVersion = options.getVersion ?? (() => "0.0.0");
    this.getVersionServerUrl = options.getVersionServerUrl ?? (() => process.env.TRON_VERSION_SERVER_URL || DEFAULT_PERSON_AI_SERVER_BASE_URL);
    this.platformName = options.platformName ?? process.platform;
    this.archName = options.archName ?? process.arch;
    this.execPath = options.execPath ?? process.execPath;
    this.env = options.env ?? process.env;
    this.fetchImpl = options.fetchImpl ?? globalThis.fetch?.bind(globalThis);
    this.spawnImpl = options.spawnImpl ?? defaultSpawn;
    this.openInstaller = options.openInstaller ?? (async () => "desktop-open-not-configured");
    this.exit = options.exit ?? (() => {});
    this.onStatus = options.onStatus ?? (() => {});
    this.onLog = options.onLog ?? (() => {});
    this.status = { type: "idle" };
    this.update = null;
    this.downloadPromise = null;
    this.logPath = options.logPath ?? defaultUpdaterLogPath(this.dataDir);
    this.tempDir = options.tempDir ?? os.tmpdir();
    this.powershellPath = options.powershellPath ?? null;
  }

  getStatus() {
    return cloneStatus(this.status);
  }

  setStatus(status) {
    if (!UPDATE_TYPES.has(status.type)) {
      throw new Error(`unknown update status: ${status.type}`);
    }
    if (this.status.type !== status.type) {
      this.onLog(status.type === "error" ? "ERROR" : "INFO",
        status.type === "error" ? status.message : `Update status: ${status.type}`,
        { operation: "desktop.update", state: status.type, platform: this.platformName, architecture: this.archName });
    }
    this.status = { installationMode: this.platformName === "win32" ? "automatic" : "manual", ...status };
    this.onStatus(this.getStatus());
    return this.getStatus();
  }

  requireFetch() {
    if (typeof this.fetchImpl !== "function") {
      throw new Error("fetch is not available in the Electron runtime");
    }
    return this.fetchImpl;
  }

  requireToken(accessToken) {
    const token = String(accessToken || "").trim();
    if (!token) throw new Error("access token is required for update checks");
    return token;
  }

  async requestJson(suffix, token, operation) {
    const fetchImpl = this.requireFetch();
    const url = buildApiUrl(this.getVersionServerUrl(), suffix);
    const response = await fetchImpl(url, {
      headers: {
        Authorization: `Bearer ${token}`,
        "X-Product-Code": PRODUCT_CODE,
        Accept: "application/json"
      }
    });
    return readJsonResponse(response, operation);
  }

  async check(accessToken) {
    if (this.downloadPromise || ["checking", "downloaded", "installing"].includes(this.status.type)) return this.getStatus();
    const token = this.requireToken(accessToken);
    this.setStatus({ type: "checking" });

    try {
      const fetchImpl = this.requireFetch();
      const url = buildApiUrl(this.getVersionServerUrl(), `/versions/latest?product_code=${encodeURIComponent(PRODUCT_CODE)}`);
      const response = await fetchImpl(url, {
        headers: {
          Authorization: `Bearer ${token}`,
          "X-Product-Code": PRODUCT_CODE,
          Accept: "application/json"
        }
      });

      if (response.status === 404) {
        this.update = null;
        return this.setStatus({ type: "upToDate" });
      }

      const latest = await readJsonResponse(response, "checking for updates");
      const version = normalizeVersion(latest?.version_number ?? latest?.versionNumber);
      if (!version) throw new Error("version service returned no valid version number");

      if (compareVersions(version, this.getVersion()) <= 0) {
        this.update = null;
        return this.setStatus({ type: "upToDate" });
      }

      const osType = currentOsType(this.platformName, this.archName);
      const packages = Array.isArray(latest?.packages) ? latest.packages : [];
      const extension = this.platformName === "linux"
        ? await installedLinuxPackageExtension(this.execPath, this.env)
        : "";
      const packageInfo = this.platformName === "linux" && !extension
        ? null
        : selectPackage(packages, osType, extension);
      if (!packageInfo) {
        this.update = null;
        this.onLog("INFO", extension
          ? "No update package matches the current Linux installation format"
          : "No update package published for the current platform", {
          operation: "desktop.update.check", version, platform: this.platformName, architecture: this.archName, extension
        });
        return this.setStatus({ type: "upToDate" });
      }

      const versionId = String(latest?.id || "").trim();
      if (!versionId) throw new Error("version service returned no version id");

      this.update = {
        version,
        versionId,
        packageId: packageId(packageInfo),
        packageInfo,
        fileName: resolveInstallerFileName(packageInfo, version, this.platformName)
      };
      return this.setStatus({
        type: "updateAvailable",
        version,
        versionId,
        releaseDate: String(latest?.release_date ?? latest?.releaseDate ?? ""),
        fileName: this.update.fileName
      });
    } catch (error) {
      this.update = null;
      this.setStatus({ type: "error", message: describeError(error) });
      throw error;
    }
  }

  async startDownload(accessToken) {
    if (this.downloadPromise) return true;
    if (this.status.type !== "updateAvailable" || !this.update) {
      throw new Error("no downloadable update is available");
    }

    const token = this.requireToken(accessToken);
    this.downloadPromise = this.download(token).then(() => this.apply()).finally(() => {
      this.downloadPromise = null;
    });
    await this.downloadPromise;
    return true;
  }

  async download(token) {
    const update = this.update;
    this.setStatus({ type: "downloading", version: update.version, progress: 0 });

    const updatesDir = path.join(this.dataDir, "updates");
    const finalPath = path.join(updatesDir, update.fileName);
    const partialPath = `${finalPath}.part`;

    try {
      const downloadPayload = await this.requestJson(
        `/versions/${encodeURIComponent(update.versionId)}/download?package_id=${encodeURIComponent(update.packageId)}`,
        token,
        "requesting update download"
      );
      const downloadUrl = String(downloadPayload?.download_url ?? downloadPayload?.downloadUrl ?? "").trim();
      if (!downloadUrl) throw new Error("version service returned no download URL");

      const downloadResponse = await this.requireFetch()(downloadUrl, { headers: { Accept: "application/octet-stream" } });
      if (!downloadResponse.ok) {
        throw readResponseError(downloadResponse, null, "downloading update");
      }
      if (!downloadResponse.body || typeof downloadResponse.body.getReader !== "function") {
        throw new Error("update download response has no readable body");
      }

      await fsp.mkdir(updatesDir, { recursive: true });
      await fsp.rm(partialPath, { force: true });
      const writer = fs.createWriteStream(partialPath, { flags: "wx" });
      let writerError = null;
      writer.on("error", (error) => {
        writerError = error;
      });
      const reader = downloadResponse.body.getReader();
      const total = Number(downloadResponse.headers?.get?.("content-length") || 0);
      let downloaded = 0;

      try {
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          if (!value || value.length === 0) continue;
          downloaded += value.length;
          if (!writer.write(Buffer.from(value))) await waitForWriterDrain(writer);
          if (total > 0) {
            this.setStatus({
              type: "downloading",
              version: update.version,
              progress: Math.min(100, (downloaded / total) * 100)
            });
          }
        }
        if (writerError) throw writerError;
        const completed = finished(writer, { cleanup: true });
        writer.end();
        await completed;
        if (!downloaded || (total > 0 && downloaded !== total)) throw new Error("update download is incomplete; retry the download");
      } catch (error) {
        await new Promise((resolve) => {
          if (writer.closed) {
            resolve();
            return;
          }
          writer.once("close", resolve);
          writer.once("error", resolve);
          writer.destroy();
        });
        throw error;
      }

      await fsp.rm(finalPath, { force: true });
      await fsp.rename(partialPath, finalPath);
      this.setStatus({
        type: "downloaded",
        version: update.version,
        filePath: finalPath,
        fileName: update.fileName
      });
      return this.getStatus();
    } catch (error) {
      await fsp.rm(partialPath, { force: true }).catch(() => {});
      this.setStatus({ type: "error", message: describeError(error) });
      throw error;
    }
  }

  async apply() {
    if (this.status.type === "installing") return true;
    if (this.status.type !== "downloaded") throw new Error("no downloaded update is available");
    const version = this.status.version;
    try {
      const filePath = String(this.status.filePath || "");
      if (!filePath || !fs.existsSync(filePath)) throw new Error("downloaded update file is missing");

      if (this.platformName === "darwin" || this.platformName === "linux") {
        if (this.platformName === "linux" && filePath.toLowerCase().endsWith(".appimage")) await fsp.chmod(filePath, 0o755);
        const openError = await this.openInstaller(filePath);
        if (openError) throw new Error(String(openError));
        if (this.platformName === "darwin") {
          // The DMG is user-driven, but the running copy must exit before its
          // replacement can be copied into Applications.
          this.setStatus({ type: "installing", version });
          setTimeout(() => this.exit(0), 600).unref?.();
        }
        return true;
      }

      if (this.platformName !== "win32") throw new Error(`automatic installation is not supported on ${this.platformName}`);

      const installDir = path.win32.dirname(this.execPath);
      const executableName = path.win32.basename(this.execPath) || "tron.exe";
      const stagingRoot = resolveWindowsStagingRoot(this.tempDir, installDir, this.env);
      const stagingDir = await fsp.mkdtemp(path.join(stagingRoot, "tron-update-"));
      const stagedInstallerPath = path.join(stagingDir, path.basename(filePath));
      try {
        await fsp.copyFile(filePath, stagedInstallerPath);
        const powershellExecutable = this.powershellPath ?? resolveWindowsPowerShellPath(this.env);
        const script = buildWindowsUpdateScript({
          installerPath: stagedInstallerPath,
          sourceInstallerPath: filePath,
          logPath: this.logPath,
          installDir,
          executableName,
          parentPid: process.pid,
          workingDir: stagingRoot
        });

        this.setStatus({ type: "installing", version });
        this.onLog("INFO", "Starting Windows update helper", {
          operation: "desktop.update.apply",
          version,
          sourceInstallerPath: filePath,
          installerPath: stagedInstallerPath,
          helperExecutable: powershellExecutable,
          launcherPid: process.pid,
          installDir,
          executableName,
          helperLogPath: this.logPath
        });
        const child = this.spawnImpl(powershellExecutable, [
          "-NoProfile",
          "-NonInteractive",
          "-WindowStyle", "Hidden",
          "-ExecutionPolicy", "Bypass",
          "-EncodedCommand", encodePowerShellCommand(script)
        ], {
          detached: true,
          stdio: ["ignore", "pipe", "pipe"],
          windowsHide: true,
          cwd: stagingRoot
        });
        child.stdin?.on("error", () => {});
        child.stdout?.on("error", () => {});
        child.stderr?.on("error", () => {});
        this.onLog("INFO", "Windows update helper process created", {
          operation: "desktop.update.apply", version, helperPid: child.pid ?? null
        });
        try { await waitForHelperReady(child); }
        catch (error) { child.stdin?.end(); child.kill?.(); throw error; }
        this.onLog("INFO", "Windows update helper reported ready; scheduling forced main-process exit", {
          operation: "desktop.update.apply", version, helperPid: child.pid ?? null, exitDelayMs: 600
        });
        child.unref?.();
        child.stdin?.unref?.();
        child.stdout?.unref?.();
        child.stderr?.unref?.();
        setTimeout(() => {
          this.onLog("INFO", "Forcing main process exit for update installation", {
            operation: "desktop.update.apply", version, helperPid: child.pid ?? null
          });
          this.exit(0);
        }, 600).unref?.();
        return true;
      } catch (error) {
        await fsp.rm(stagingDir, { recursive: true, force: true }).catch(() => {});
        throw error;
      }
    } catch (error) {
      this.setStatus({ type: "error", version, message: describeError(error) });
      throw error;
    }
  }
}

function createUpdater(options) {
  return new Updater(options);
}

module.exports = {
  PRODUCT_CODE,
  UPDATE_STATUS_EVENT,
  UPDATE_HELPER_READY,
  OS_TYPES,
  Updater,
  buildApiUrl,
  buildWindowsUpdateScript,
  compareVersions,
  createUpdater,
  currentOsType,
  encodePowerShellCommand,
  isWindowsSubPath,
  normalizeVersion,
  readJsonResponse,
  resolveInstallerFileName,
  resolveWindowsPowerShellPath,
  runApplyUpdate,
  waitForLauncherExit
};
