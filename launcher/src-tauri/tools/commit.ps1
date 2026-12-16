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
$ErrorActionPreference = "Continue"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$message = (Resolve-Path $MessageFile).Path
$node = Split-Path (Get-Command node).Source
# Git's own launcher folder (Git\cmd). Started from Git Bash, "git" is Git\ucrt64\bin\git.exe, and
# under that one the hook's shell cannot run npx: the hook is then skipped without failing the commit.
$git = Split-Path (Get-Command git).Source
$cmdGit = Join-Path (Split-Path (Split-Path $git)) "cmd"
if (Test-Path (Join-Path $cmdGit "git.exe")) { $git = $cmdGit }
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
$output = git commit -F $message -- @Paths 2>&1 | Out-String
$code = $LASTEXITCODE
Write-Output $output
if ($output -match "Can't find Husky") {
  Write-Output "THE PRE-COMMIT HOOK DID NOT RUN (see above). The commit was made without it: say so in your report."
  exit 3
}
exit $code
