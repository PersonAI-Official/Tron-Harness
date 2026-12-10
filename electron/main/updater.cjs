const crypto = require("node:crypto");
const fs = require("node:fs");
const fsp = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { execFile, spawn: defaultSpawn } = require("node:child_process");
const { finished } = require("node:stream/promises");
const { promisify } = require("node:util");
const {
  DEFAULT_GITHUB_RELEASE_REPO,
  DEFAULT_PERSON_AI_SERVER_BASE_URL
} = require("./helpers.cjs");
const {
  DEFAULT_GITHUB_API_BASE_URL,
  DEFAULT_GITHUB_WEB_BASE_URL,
  GITHUB_USER_AGENT,
  compareVersions,
  ensureReleaseAssets,
  listGithubReleases,
  normalizeGithubRepo,
  normalizeVersion,
  resolveGithubAssetSha256,
  selectGithubDesktopAsset,
  validateDownloadUrl
} = require("./github-release.cjs");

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
    // Wait for "close" rather than "exit" so buffered stdout/stderr chunks drain first.
    const closed = (code, signal) => {
      const detail = [errors.trim(), output.trim()].filter(Boolean).join(" | ");
      const suffix = signal ? `${code ?? "null"}, ${signal}` : `${code ?? "null"}`;
      done(new Error(detail || `update helper exited before ready (${suffix})`));
    };
    const failed = (error) => done(error);
    const done = (error) => {
      clearTimeout(timer);
      child.stdout?.removeListener("data", stdout);
      child.stderr?.removeListener("data", stderr);
      child.removeListener("error", failed);
      child.removeListener("close", closed);
      error ? reject(error) : resolve();
    };
    child.stdout?.on("data", stdout);
    child.stderr?.on("data", stderr);
    child.once("error", failed);
    child.once("close", closed);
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

function resolveWindowsCmdPath(env = process.env) {
  const comspec = String(env?.ComSpec || env?.COMSPEC || "").trim();
  if (comspec && (process.platform !== "win32" || fs.existsSync(comspec))) {
    return comspec;
  }
  const systemRoot = String(env?.SystemRoot || env?.WINDIR || "C:\\Windows").trim() || "C:\\Windows";
  const candidate = path.win32.join(systemRoot, "System32", "cmd.exe");
  if (process.platform === "win32" && !fs.existsSync(candidate)) {
    return "cmd.exe";
  }
  return candidate;
}

function psSingleQuote(value) {
  return `'${String(value ?? "").replace(/'/g, "''")}'`;
}

function cmdSetVar(name, value) {
  const safe = String(value ?? "").replace(/["\r\n]/g, "").replace(/%/g, "%%");
  return `set "${name}=${safe}"`;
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
  workingDir,
  currentVersion,
  targetVersion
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
    `$currentVersion = ${psSingleQuote(currentVersion || "")}`,
    `$targetVersion = ${psSingleQuote(targetVersion || "")}`,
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
    "function Get-InstallDirProcesses([string]$dirPrefix) {",
    "  $procs = @()",
    "  foreach ($proc in @(Get-Process -ErrorAction SilentlyContinue)) {",
    "    try {",
    "      if ($proc.Id -ne $PID -and $proc.Path -and $proc.Path.StartsWith($dirPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {",
    "        $procs += $proc",
    "      }",
    "    } catch {}",
    "  }",
    "  return $procs",
    "}",
    "function Resolve-AppExecutable {",
    "  $candidates = @()",
    "  if ($executableName) { $candidates += (Join-Path $installDir $executableName) }",
    "  foreach ($fallback in @('tron.exe', 'Tron.exe')) {",
    "    $candidate = Join-Path $installDir $fallback",
    "    if ($candidates -notcontains $candidate) { $candidates += $candidate }",
    "  }",
    "  return ($candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1)",
    "}",
    "function Get-ExecutableSnapshot([string]$exePath) {",
    "  if (-not $exePath -or -not (Test-Path -LiteralPath $exePath)) { return $null }",
    "  try {",
    "    $item = Get-Item -LiteralPath $exePath -ErrorAction Stop",
    "    $productVer = ''",
    "    try { $productVer = [string]$item.VersionInfo.ProductVersion } catch {}",
    "    return [pscustomobject]@{",
    "      Path = $item.FullName",
    "      Length = [int64]$item.Length",
    "      LastWriteTimeUtc = $item.LastWriteTimeUtc.ToString('o')",
    "      ProductVersion = $productVer",
    "    }",
    "  } catch {",
    "    return $null",
    "  }",
    "}",
    "try {",
    "  Write-UpdaterLog \"update helper started: pid=$PID; launcherPid=$parentPid; installer=$installerPath; installDir=$installDir; currentVersion=$currentVersion; targetVersion=$targetVersion\"",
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
    "  $remaining = @()",
    "  while ((Get-Date) -lt $childDeadline) {",
    "    $remaining = @(Get-InstallDirProcesses $normalizedInstallDir)",
    "    if ($remaining.Count -eq 0) { break }",
    "    Start-Sleep -Milliseconds 200",
    "  }",
    "  if ($remaining.Count -gt 0) {",
    "    $procSummary = ($remaining | ForEach-Object { \"$($_.ProcessName)($($_.Id)):$($_.Path)\" }) -join ', '",
    "    Write-UpdaterLog \"update helper terminating remaining install-dir processes: $procSummary\"",
    "    foreach ($proc in $remaining) {",
    "      try { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue } catch {}",
    "    }",
    "    $killDeadline = (Get-Date).AddSeconds(5)",
    "    while ((Get-Date) -lt $killDeadline) {",
    "      $remaining = @(Get-InstallDirProcesses $normalizedInstallDir)",
    "      if ($remaining.Count -eq 0) { break }",
    "      Start-Sleep -Milliseconds 200",
    "    }",
    "    if ($remaining.Count -gt 0) {",
    "      $stillRunning = ($remaining | ForEach-Object { \"$($_.ProcessName)($($_.Id)):$($_.Path)\" }) -join ', '",
    "      Write-UpdaterLog \"update helper failed: install-dir processes remained active: $stillRunning\"",
    "      exit 1",
    "    }",
    "  }",
    "  $beforeExePath = Resolve-AppExecutable",
    "  $beforeSnapshot = Get-ExecutableSnapshot $beforeExePath",
    "  if ($beforeSnapshot) {",
    "    Write-UpdaterLog \"update helper pre-install executable: path=$($beforeSnapshot.Path); productVersion=$($beforeSnapshot.ProductVersion); length=$($beforeSnapshot.Length); mtime=$($beforeSnapshot.LastWriteTimeUtc)\"",
    "  }",
    "  # NSIS requires /D= to be last and unquoted even when installDir contains spaces.",
    "  $installerArgs = \"--updated /S /D=$installDir\"",
    "  Write-UpdaterLog \"update helper starting NSIS installer: $installerPath; args=$installerArgs; cwd=$workingDir\"",
    "  # Cache Handle before waiting so PowerShell 5.1 preserves ExitCode for fast exits.",
    "  $installerProc = Start-Process -FilePath $installerPath -ArgumentList $installerArgs -WorkingDirectory $workingDir -WindowStyle Hidden -PassThru",
    "  if (-not $installerProc) {",
    "    Write-UpdaterLog 'update helper failed: NSIS installer returned no process handle'",
    "    exit 1",
    "  }",
    "  try { $null = $installerProc.Handle } catch {}",
    "  if (-not $installerProc.HasExited) { $installerProc.WaitForExit() }",
    "  $exitCode = $installerProc.ExitCode",
    "  Write-UpdaterLog \"update helper NSIS installer exited: code=$exitCode\"",
    "  if ($null -eq $exitCode -or $exitCode -ne 0) {",
    "    Write-UpdaterLog \"update helper failed: NSIS installer did not succeed (code=$exitCode)\"",
    "    exit 1",
    "  }",
    "  $executablePath = Resolve-AppExecutable",
    "  if (-not $executablePath) {",
    "    Write-UpdaterLog \"update helper failed: updated executable not found in $installDir\"",
    "    exit 1",
    "  }",
    "  $afterSnapshot = Get-ExecutableSnapshot $executablePath",
    "  if ($afterSnapshot) {",
    "    Write-UpdaterLog \"update helper post-install executable: path=$($afterSnapshot.Path); productVersion=$($afterSnapshot.ProductVersion); length=$($afterSnapshot.Length); mtime=$($afterSnapshot.LastWriteTimeUtc)\"",
    "    if ($currentVersion -and $targetVersion -and ($currentVersion -ne $targetVersion) -and $beforeSnapshot -and ($afterSnapshot.Path -eq $beforeSnapshot.Path) -and ($afterSnapshot.Length -eq $beforeSnapshot.Length) -and ($afterSnapshot.LastWriteTimeUtc -eq $beforeSnapshot.LastWriteTimeUtc) -and ($afterSnapshot.ProductVersion -eq $beforeSnapshot.ProductVersion)) {",
    "      Write-UpdaterLog \"update helper failed: executable in $installDir was not replaced by installer (still $($afterSnapshot.ProductVersion))\"",
    "      exit 1",
    "    }",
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
    "    try { Remove-Item -LiteralPath $installerPath -Force -ErrorAction SilentlyContinue } catch {}",
    "  }",
    "  $stagingParent = if ($installerPath) { [System.IO.Path]::GetDirectoryName($installerPath) } else { '' }",
    "  if ($stagingParent -and ([System.IO.Path]::GetFileName($stagingParent) -like 'tron-update-*') -and (Test-Path -LiteralPath $stagingParent)) {",
    "    try { Remove-Item -LiteralPath $stagingParent -Recurse -Force -ErrorAction SilentlyContinue } catch {}",
    "  }",
    "}"
  ].join("\n");
}

function buildWindowsCmdUpdateScript({
  installerPath,
  sourceInstallerPath,
  stagedPs1Path,
  logPath,
  installDir,
  executableName,
  parentPid
}) {
  const logDir = path.win32.dirname(String(logPath || ""));
  return [
    "@echo off",
    "setlocal EnableExtensions DisableDelayedExpansion",
    "chcp 65001 >nul 2>&1",
    cmdSetVar("INSTALLER_PATH", installerPath),
    cmdSetVar("SOURCE_INSTALLER_PATH", sourceInstallerPath || ""),
    cmdSetVar("STAGED_PS1_PATH", stagedPs1Path || ""),
    cmdSetVar("LOG_PATH", logPath),
    cmdSetVar("LOG_DIR", logDir),
    cmdSetVar("INSTALL_DIR", installDir),
    cmdSetVar("EXECUTABLE_NAME", executableName || "tron.exe"),
    cmdSetVar("PARENT_PID", String(Number(parentPid))),
    "if not exist \"%LOG_DIR%\" mkdir \"%LOG_DIR%\" >nul 2>&1",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) started: launcherPid=%PARENT_PID%; installer=%INSTALLER_PATH%; installDir=%INSTALL_DIR%",
    `echo ${UPDATE_HELPER_READY}`,
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) reported ready to launcher",
    "set /a WAIT_COUNT=0",
    ":wait_launcher",
    "if %WAIT_COUNT% GEQ 120 goto launcher_timeout",
    "tasklist /FI \"PID eq %PARENT_PID%\" /FO CSV /NH 2>nul | findstr /C:\",\\\"%PARENT_PID%\\\",\" >nul 2>&1",
    "if errorlevel 1 goto launcher_exited",
    "ping -n 2 127.0.0.1 >nul",
    "set /a WAIT_COUNT+=1",
    "goto wait_launcher",
    ":launcher_timeout",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) timed out waiting for launcher PID %PARENT_PID%",
    "goto cleanup_fail",
    ":launcher_exited",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd): launcher process %PARENT_PID% exited",
    "ping -n 3 127.0.0.1 >nul",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) starting NSIS installer: %INSTALLER_PATH%; args=--updated /S /D=%INSTALL_DIR%",
    "\"%INSTALLER_PATH%\" --updated /S /D=%INSTALL_DIR%",
    "set \"NSIS_EXIT=%ERRORLEVEL%\"",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) NSIS installer exited: code=%NSIS_EXIT%",
    "if not \"%NSIS_EXIT%\"==\"0\" goto cleanup_fail",
    "set \"EXE_PATH=%INSTALL_DIR%\\%EXECUTABLE_NAME%\"",
    "if exist \"%EXE_PATH%\" goto found_exe",
    "set \"EXE_PATH=%INSTALL_DIR%\\tron.exe\"",
    "if exist \"%EXE_PATH%\" goto found_exe",
    "set \"EXE_PATH=%INSTALL_DIR%\\Tron.exe\"",
    "if exist \"%EXE_PATH%\" goto found_exe",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) failed: updated executable not found in %INSTALL_DIR%",
    "goto cleanup_fail",
    ":found_exe",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) launching updated app: %EXE_PATH%",
    "start \"\" /D \"%INSTALL_DIR%\" \"%EXE_PATH%\" --updated",
    "if errorlevel 1 goto launch_failed",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) installed and launched app: executable=%EXE_PATH%",
    "if exist \"%SOURCE_INSTALLER_PATH%\" del /f /q \"%SOURCE_INSTALLER_PATH%\" >nul 2>&1",
    "call :cleanup_staging",
    "exit /b 0",
    ":launch_failed",
    ">>\"%LOG_PATH%\" 2>&1 echo [%DATE% %TIME%] update helper (cmd) failed to launch updated app: %EXE_PATH%",
    "goto cleanup_fail",
    ":cleanup_staging",
    "if exist \"%INSTALLER_PATH%\" del /f /q \"%INSTALLER_PATH%\" >nul 2>&1",
    "if exist \"%STAGED_PS1_PATH%\" del /f /q \"%STAGED_PS1_PATH%\" >nul 2>&1",
    "exit /b 0",
    ":cleanup_fail",
    "call :cleanup_staging",
    "exit /b 1"
  ].join("\r\n");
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
    this.getGithubRepo = options.getGithubRepo ?? (() => process.env.TRON_GITHUB_RELEASE_REPO || DEFAULT_GITHUB_RELEASE_REPO);
    this.getUpdateSources = options.getUpdateSources ?? null;
    this.githubApiBaseUrl = options.githubApiBaseUrl ?? DEFAULT_GITHUB_API_BASE_URL;
    this.githubWebBaseUrl = options.githubWebBaseUrl ?? DEFAULT_GITHUB_WEB_BASE_URL;
    this.checkTimeoutMs = options.checkTimeoutMs ?? 20000;
    this.downloadTimeoutMs = options.downloadTimeoutMs ?? 10 * 60 * 1000;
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
    this.cmdPath = options.cmdPath ?? null;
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
        {
          operation: "desktop.update",
          state: status.type,
          source: status.source ?? undefined,
          platform: this.platformName,
          architecture: this.archName
        });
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

  personAiHeaders(token) {
    const headers = {
      "X-Product-Code": PRODUCT_CODE,
      Accept: "application/json"
    };
    if (token) {
      headers.Authorization = `Bearer ${token}`;
    }
    return headers;
  }

  async requestJson(suffix, token, operation, serverUrl) {
    const fetchImpl = this.requireFetch();
    const url = buildApiUrl(serverUrl || this.getVersionServerUrl(), suffix);
    const response = await fetchImpl(url, {
      headers: this.personAiHeaders(token),
      signal: AbortSignal.timeout(this.checkTimeoutMs)
    });
    return readJsonResponse(response, operation);
  }

  resolveCheckSources() {
    if (typeof this.getUpdateSources === "function") {
      const settings = this.getUpdateSources();
      const allSources = Array.isArray(settings?.sources) ? settings.sources : [];
      const enabled = allSources.filter((item) => item && item.enabled);
      if (settings?.activeSourceId && settings.activeSourceId !== "auto") {
        const selected = enabled.find((item) => item.id === settings.activeSourceId);
        return selected ? [selected] : [];
      }
      return enabled;
    }

    return [
      {
        id: "builtin-personai",
        name: "PersonAI",
        type: "personai",
        enabled: true,
        priority: 1,
        serverUrl: this.getVersionServerUrl()
      },
      {
        id: "builtin-github",
        name: "GitHub Release",
        type: "github",
        enabled: true,
        priority: 2,
        githubRepo: this.getGithubRepo(),
        githubApiBaseUrl: this.githubApiBaseUrl,
        githubWebBaseUrl: this.githubWebBaseUrl
      }
    ];
  }

  async checkPersonAiSource(sourceConfig, token, extension, { includeCurrentVersion = false } = {}) {
    const fetchImpl = this.requireFetch();
    const serverUrl = sourceConfig?.serverUrl || this.getVersionServerUrl();
    const url = buildApiUrl(serverUrl, `/versions/latest?product_code=${encodeURIComponent(PRODUCT_CODE)}`);
    const response = await fetchImpl(url, {
      headers: this.personAiHeaders(token),
      signal: AbortSignal.timeout(this.checkTimeoutMs)
    });

    if (response.status === 404) {
      return { status: "upToDate", source: "personai", sourceId: sourceConfig?.id, sourceName: sourceConfig?.name };
    }

    const latest = await readJsonResponse(response, "checking PersonAI updates");
    const version = normalizeVersion(latest?.version_number ?? latest?.versionNumber);
    if (!version) throw new Error("version service returned no valid version number");
    const releaseDate = String(latest?.release_date ?? latest?.releaseDate ?? "");

    if (compareVersions(version, this.getVersion()) <= 0) {
      return {
        status: "upToDate",
        source: "personai",
        sourceId: sourceConfig?.id,
        sourceName: sourceConfig?.name,
        ...(includeCurrentVersion ? { latestVersion: version, releaseDate } : {})
      };
    }

    const osType = currentOsType(this.platformName, this.archName);
    const packages = Array.isArray(latest?.packages) ? latest.packages : [];
    const packageInfo = this.platformName === "linux" && !extension
      ? null
      : selectPackage(packages, osType, extension);
    if (!packageInfo) {
      this.onLog("INFO", extension
        ? "No PersonAI update package matches the current Linux installation format"
        : "No PersonAI update package published for the current platform", {
        operation: "desktop.update.check", source: "personai", sourceId: sourceConfig?.id, version, platform: this.platformName, architecture: this.archName, extension
      });
      return {
        status: "upToDate",
        source: "personai",
        sourceId: sourceConfig?.id,
        sourceName: sourceConfig?.name,
        ...(includeCurrentVersion ? { latestVersion: version, releaseDate } : {})
      };
    }

    const versionId = String(latest?.id || "").trim();
    if (!versionId) throw new Error("version service returned no version id");

    return {
      status: "available",
      candidate: {
        source: "personai",
        sourceId: sourceConfig?.id || "builtin-personai",
        sourceName: sourceConfig?.name || "PersonAI",
        serverUrl,
        version,
        versionId,
        packageId: packageId(packageInfo),
        packageInfo,
        releaseDate,
        fileName: resolveInstallerFileName(packageInfo, version, this.platformName)
      }
    };
  }

  async checkGithubSource(sourceConfig, extension, { includeCurrentVersion = false } = {}) {
    const repo = normalizeGithubRepo(sourceConfig?.githubRepo || this.getGithubRepo());
    const apiBaseUrl = sourceConfig?.githubApiBaseUrl || this.githubApiBaseUrl;
    const webBaseUrl = sourceConfig?.githubWebBaseUrl || this.githubWebBaseUrl;
    const fetchImpl = this.requireFetch();
    const signal = AbortSignal.timeout(this.checkTimeoutMs);
    const releases = await listGithubReleases({
      repo,
      fetchImpl,
      apiBaseUrl,
      webBaseUrl,
      signal
    });

    const latestVersion = releases[0]?.version || "";
    const latestReleaseDate = releases[0]?.releaseDate || "";

    if (this.platformName === "linux" && !extension) {
      return {
        status: "upToDate",
        source: "github",
        sourceId: sourceConfig?.id,
        sourceName: sourceConfig?.name,
        ...(includeCurrentVersion ? { latestVersion, releaseDate: latestReleaseDate } : {})
      };
    }

    const newerReleases = releases.filter((release) => compareVersions(release.version, this.getVersion()) > 0);
    if (newerReleases.length === 0) {
      return {
        status: "upToDate",
        source: "github",
        sourceId: sourceConfig?.id,
        sourceName: sourceConfig?.name,
        ...(includeCurrentVersion ? { latestVersion, releaseDate: latestReleaseDate } : {})
      };
    }

    for (const release of newerReleases) {
      const populated = await ensureReleaseAssets(release, {
        repo,
        fetchImpl,
        webBaseUrl,
        signal
      });
      const asset = selectGithubDesktopAsset(populated.assets, {
        platformName: this.platformName,
        archName: this.archName,
        linuxExtension: extension
      });
      if (!asset) continue;

      return {
        status: "available",
        candidate: {
          source: "github",
          sourceId: sourceConfig?.id || "builtin-github",
          sourceName: sourceConfig?.name || "GitHub Release",
          version: populated.version,
          versionId: populated.tagName,
          release: populated,
          asset,
          releaseDate: populated.releaseDate,
          fileName: sanitizeFileName(asset.name) || resolveInstallerFileName({}, populated.version, this.platformName)
        }
      };
    }

    this.onLog("INFO", extension
      ? "No GitHub Release update asset matches the current Linux installation format"
      : "No GitHub Release update asset published for the current platform", {
      operation: "desktop.update.check",
      source: "github",
      sourceId: sourceConfig?.id,
      version: newerReleases[0].version,
      platform: this.platformName,
      architecture: this.archName,
      extension
    });
    return {
      status: "upToDate",
      source: "github",
      sourceId: sourceConfig?.id,
      sourceName: sourceConfig?.name,
      ...(includeCurrentVersion ? { latestVersion, releaseDate: latestReleaseDate } : {})
    };
  }

  async testSource(sourceConfig, accessToken) {
    const token = String(accessToken || "").trim();
    const extension = this.platformName === "linux"
      ? await installedLinuxPackageExtension(this.execPath, this.env)
      : "";
    try {
      const result = sourceConfig?.type === "github"
        ? await this.checkGithubSource(sourceConfig, extension, { includeCurrentVersion: true })
        : await this.checkPersonAiSource(sourceConfig, token, extension, { includeCurrentVersion: true });
      if (result.status === "available" && result.candidate) {
        return {
          ok: true,
          hasUpdate: true,
          latestVersion: result.candidate.version,
          fileName: result.candidate.fileName,
          releaseDate: result.candidate.releaseDate
        };
      }
      return {
        ok: true,
        hasUpdate: false,
        latestVersion: result.latestVersion || "",
        releaseDate: result.releaseDate || ""
      };
    } catch (error) {
      return {
        ok: false,
        message: describeError(error)
      };
    }
  }

  async check(accessToken) {
    if (this.downloadPromise || ["checking", "downloaded", "installing"].includes(this.status.type)) return this.getStatus();
    const token = String(accessToken || "").trim();
    this.setStatus({ type: "checking" });

    try {
      const configuredSources = this.resolveCheckSources();
      if (configuredSources.length === 0) {
        throw new Error("no update sources are enabled");
      }

      const extension = this.platformName === "linux"
        ? await installedLinuxPackageExtension(this.execPath, this.env)
        : "";
      const sourceSpecs = configuredSources.map((sourceConfig, index) => ({
        sourceConfig,
        order: index,
        run: () => (sourceConfig.type === "github"
          ? this.checkGithubSource(sourceConfig, extension)
          : this.checkPersonAiSource(sourceConfig, token, extension))
      }));
      const settled = await Promise.allSettled(sourceSpecs.map((spec) => spec.run()));

      const availableCandidates = [];
      const errors = [];
      let anySucceeded = false;

      settled.forEach((result, index) => {
        const { sourceConfig, order } = sourceSpecs[index];
        if (result.status === "rejected") {
          const message = describeError(result.reason);
          errors.push({ source: sourceConfig.name || sourceConfig.type, message, error: result.reason });
          this.onLog("WARN", `Update source check failed (${sourceConfig.name || sourceConfig.type}): ${message}`, {
            operation: "desktop.update.check",
            source: sourceConfig.type,
            sourceId: sourceConfig.id,
            platform: this.platformName,
            architecture: this.archName
          });
          return;
        }
        anySucceeded = true;
        if (result.value?.status === "available" && result.value.candidate) {
          availableCandidates.push({ ...result.value.candidate, _order: order });
        }
      });

      if (availableCandidates.length > 0) {
        let highestVersion = availableCandidates[0].version;
        for (const candidate of availableCandidates.slice(1)) {
          if (compareVersions(candidate.version, highestVersion) > 0) {
            highestVersion = candidate.version;
          }
        }
        const highestCandidates = availableCandidates.filter((candidate) => compareVersions(candidate.version, highestVersion) === 0);
        if (typeof this.getUpdateSources === "function") {
          highestCandidates.sort((left, right) => left._order - right._order);
        } else {
          const preferredOrder = token ? ["personai", "github"] : ["github", "personai"];
          highestCandidates.sort((left, right) => preferredOrder.indexOf(left.source) - preferredOrder.indexOf(right.source));
        }
        const primary = highestCandidates[0];

        this.update = {
          version: primary.version,
          versionId: primary.versionId,
          source: primary.source,
          sourceId: primary.sourceId,
          sourceName: primary.sourceName,
          releaseDate: primary.releaseDate,
          fileName: primary.fileName,
          candidates: highestCandidates
        };
        return this.setStatus({
          type: "updateAvailable",
          source: primary.source,
          sourceId: primary.sourceId,
          sourceName: primary.sourceName,
          version: primary.version,
          versionId: primary.versionId,
          releaseDate: primary.releaseDate,
          fileName: primary.fileName
        });
      }

      if (anySucceeded) {
        this.update = null;
        return this.setStatus({ type: "upToDate" });
      }

      const combinedMessage = errors.map((entry) => `${entry.source}: ${entry.message}`).join("; ");
      throw new Error(combinedMessage || "all update sources failed");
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

    const token = String(accessToken || "").trim();
    this.downloadPromise = this.download(token).then(() => this.apply()).finally(() => {
      this.downloadPromise = null;
    });
    await this.downloadPromise;
    return true;
  }

  async resolveCandidateDownload(candidate, token) {
    if (candidate.source === "github") {
      const downloadUrl = validateDownloadUrl(candidate.asset?.downloadUrl);
      const expectedSha256 = await resolveGithubAssetSha256({
        release: candidate.release,
        asset: candidate.asset,
        fetchImpl: this.requireFetch(),
        signal: AbortSignal.timeout(this.checkTimeoutMs)
      });
      return {
        downloadUrl,
        expectedSha256,
        headers: {
          Accept: "application/octet-stream",
          "User-Agent": GITHUB_USER_AGENT
        }
      };
    }

    const downloadPayload = await this.requestJson(
      `/versions/${encodeURIComponent(candidate.versionId)}/download?package_id=${encodeURIComponent(candidate.packageId)}`,
      token,
      "requesting update download",
      candidate.serverUrl
    );
    const downloadUrl = String(downloadPayload?.download_url ?? downloadPayload?.downloadUrl ?? "").trim();
    if (!downloadUrl) throw new Error("version service returned no download URL");
    const parsedUrl = new URL(downloadUrl);
    if (parsedUrl.protocol !== "http:" && parsedUrl.protocol !== "https:") {
      throw new Error("version service returned an unsupported download URL");
    }
    return {
      downloadUrl: parsedUrl.href,
      expectedSha256: "",
      headers: { Accept: "application/octet-stream" }
    };
  }

  async downloadCandidate(candidate, token, updatesDir) {
    const fileName = candidate.fileName || this.update.fileName;
    const finalPath = path.join(updatesDir, fileName);
    const partialPath = `${finalPath}.part`;

    this.setStatus({
      type: "downloading",
      version: candidate.version,
      source: candidate.source,
      sourceId: candidate.sourceId,
      sourceName: candidate.sourceName,
      progress: 0
    });

    try {
      const { downloadUrl, expectedSha256, headers } = await this.resolveCandidateDownload(candidate, token);
      const downloadResponse = await this.requireFetch()(downloadUrl, {
        headers,
        signal: AbortSignal.timeout(this.downloadTimeoutMs)
      });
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
      const total = Number(downloadResponse.headers?.get?.("content-length") || candidate.asset?.size || 0);
      const digest = expectedSha256 ? crypto.createHash("sha256") : null;
      let downloaded = 0;

      try {
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          if (!value || value.length === 0) continue;
          const chunk = Buffer.from(value);
          downloaded += chunk.length;
          digest?.update(chunk);
          if (!writer.write(chunk)) await waitForWriterDrain(writer);
          if (total > 0) {
            this.setStatus({
              type: "downloading",
              version: candidate.version,
              source: candidate.source,
              sourceId: candidate.sourceId,
              sourceName: candidate.sourceName,
              progress: Math.min(100, (downloaded / total) * 100)
            });
          }
        }
        if (writerError) throw writerError;
        const completed = finished(writer, { cleanup: true });
        writer.end();
        await completed;
        if (!downloaded || (total > 0 && downloaded !== total)) {
          throw new Error("update download is incomplete; retry the download");
        }
        if (digest && digest.digest("hex") !== expectedSha256) {
          throw new Error("update checksum mismatch; retry the download");
        }
      } catch (error) {
        await reader.cancel().catch(() => {});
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
        version: candidate.version,
        source: candidate.source,
        sourceId: candidate.sourceId,
        sourceName: candidate.sourceName,
        filePath: finalPath,
        fileName
      });
      return this.getStatus();
    } catch (error) {
      await fsp.rm(partialPath, { force: true }).catch(() => {});
      throw error;
    }
  }

  async download(token) {
    const update = this.update;
    const candidates = Array.isArray(update.candidates) && update.candidates.length > 0 ? update.candidates : [update];
    const updatesDir = path.join(this.dataDir, "updates");

    let lastError = null;
    for (let index = 0; index < candidates.length; index += 1) {
      const candidate = candidates[index];
      try {
        return await this.downloadCandidate(candidate, token, updatesDir);
      } catch (error) {
        lastError = error;
        if (index < candidates.length - 1) {
          this.onLog("WARN", `Update download from ${candidate.source} failed; falling back to ${candidates[index + 1].source}: ${describeError(error)}`, {
            operation: "desktop.update.download",
            source: candidate.source,
            fallbackSource: candidates[index + 1].source,
            version: update.version
          });
        }
      }
    }

    const failedSource = candidates.at(-1)?.source;
    this.setStatus({ type: "error", source: failedSource, message: describeError(lastError) });
    throw lastError;
  }

  async apply() {
    if (this.status.type === "installing") return true;
    if (this.status.type !== "downloaded") throw new Error("no downloaded update is available");
    const version = this.status.version;
    const source = this.status.source;
    const sourceId = this.status.sourceId;
    const sourceName = this.status.sourceName;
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
          this.setStatus({ type: "installing", version, source, sourceId, sourceName });
          setTimeout(() => this.exit(0), 600).unref?.();
        }
        return true;
      }

      if (this.platformName !== "win32") throw new Error(`automatic installation is not supported on ${this.platformName}`);

      const installDir = path.win32.dirname(this.execPath);
      const executableName = path.win32.basename(this.execPath) || "tron.exe";
      const stagingRoot = resolveWindowsStagingRoot(this.tempDir, installDir, this.env);
      await fsp.mkdir(stagingRoot, { recursive: true });
      const stagingDir = await fsp.mkdtemp(path.join(stagingRoot, "tron-update-"));
      const stagedInstallerPath = path.join(stagingDir, path.basename(filePath));
      const stagedPs1Path = path.join(stagingDir, "tron-update-helper.ps1");
      const stagedCmdPath = path.join(stagingDir, "tron-update-helper.cmd");
      try {
        await fsp.copyFile(filePath, stagedInstallerPath);
        const powershellExecutable = this.powershellPath ?? resolveWindowsPowerShellPath(this.env);
        const cmdExecutable = this.cmdPath ?? resolveWindowsCmdPath(this.env);
        const script = buildWindowsUpdateScript({
          installerPath: stagedInstallerPath,
          sourceInstallerPath: filePath,
          logPath: this.logPath,
          installDir,
          executableName,
          parentPid: process.pid,
          workingDir: stagingRoot,
          currentVersion: this.getVersion(),
          targetVersion: version
        });
        await fsp.writeFile(stagedPs1Path, `\uFEFF${script.replace(/\r?\n/g, "\r\n")}`, "utf8");

        this.setStatus({ type: "installing", version, source, sourceId, sourceName });

        const launchHelper = async (helperKind, executable, args) => {
          this.onLog("INFO", "Starting Windows update helper", {
            operation: "desktop.update.apply",
            version,
            helperKind,
            sourceInstallerPath: filePath,
            installerPath: stagedInstallerPath,
            helperExecutable: executable,
            launcherPid: process.pid,
            installDir,
            executableName,
            helperLogPath: this.logPath
          });
          const spawned = this.spawnImpl(executable, args, {
            detached: true,
            stdio: ["ignore", "pipe", "pipe"],
            windowsHide: true,
            cwd: stagingRoot
          });
          spawned.stdin?.on("error", () => {});
          spawned.stdout?.on("error", () => {});
          spawned.stderr?.on("error", () => {});
          this.onLog("INFO", "Windows update helper process created", {
            operation: "desktop.update.apply", version, helperKind, helperPid: spawned.pid ?? null
          });
          try {
            await waitForHelperReady(spawned);
            return spawned;
          } catch (error) {
            spawned.stdin?.end();
            spawned.kill?.();
            throw error;
          }
        };

        let child;
        try {
          child = await launchHelper("powershell", powershellExecutable, [
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy", "Bypass",
            "-File", stagedPs1Path
          ]);
        } catch (psError) {
          this.onLog("WARN", "Windows PowerShell update helper failed before ready; falling back to cmd helper", {
            operation: "desktop.update.apply",
            version,
            error: describeError(psError)
          });
          const cmdScript = buildWindowsCmdUpdateScript({
            installerPath: stagedInstallerPath,
            sourceInstallerPath: filePath,
            stagedPs1Path,
            logPath: this.logPath,
            installDir,
            executableName,
            parentPid: process.pid
          });
          await fsp.writeFile(stagedCmdPath, `${cmdScript.replace(/\r?\n/g, "\r\n")}\r\n`, "utf8");
          try {
            child = await launchHelper("cmd", cmdExecutable, ["/d", "/c", stagedCmdPath]);
          } catch (cmdError) {
            throw new Error(`Windows update helper failed (powershell: ${describeError(psError)}; cmd: ${describeError(cmdError)})`);
          }
        }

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
  buildWindowsCmdUpdateScript,
  buildWindowsUpdateScript,
  compareVersions,
  createUpdater,
  currentOsType,
  encodePowerShellCommand,
  isWindowsSubPath,
  normalizeVersion,
  readJsonResponse,
  resolveInstallerFileName,
  resolveWindowsCmdPath,
  resolveWindowsPowerShellPath,
  runApplyUpdate,
  waitForLauncherExit
};
