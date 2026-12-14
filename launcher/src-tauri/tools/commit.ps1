# Commits the given paths of this worktree, and nothing else, with the repo's hooks running.
#
#   powershell -NoProfile -File launcher/src-tauri/tools/commit.ps1 -MessageFile <file> <path> [<path> ...]
#
# Why a script: an agent session's PATH is thousands of characters long, and the pre-commit hook
# (husky -> lint-staged -> eslint) runs through cmd.exe, which then cannot find its commands
# ("'husky-run' is not recognized"). This runs git with a short PATH that has what the hook needs.
# Never use --no-verify instead.
param(
  [Parameter(Mandatory = $true)][string]$MessageFile,
  [Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)][string[]]$Paths
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$message = (Resolve-Path $MessageFile).Path
$node = Split-Path (Get-Command node).Source
$git = Split-Path (Get-Command git).Source
$env:PATH = @(
  (Join-Path $root "launcher\node_modules\.bin"),
  $node,
  "C:\Windows\System32",
  "C:\Windows",
  "C:\Windows\System32\wbem",   # lint-staged starts wmic
  $git,
  "C:\Program Files\Git\usr\bin"
) -join ";"
Set-Location $root
# Another agent may be committing: wait for the index instead of failing.
for ($try = 0; $try -lt 30 -and (Test-Path (Join-Path (git rev-parse --git-dir) "index.lock")); $try++) {
  Start-Sleep -Seconds 2
}
git add -- @Paths
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
git commit -F $message -- @Paths
exit $LASTEXITCODE
