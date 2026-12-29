param([string[]]$Refs = @('HEAD'))

$ErrorActionPreference = 'Stop'
$safePath = '^(README\.md|LICENSE|CONTRIBUTING\.md|THIRD-PARTY-NOTICES\.md|Cargo\.(toml|lock)|rust-toolchain\.toml|\.gitignore|\.gitattributes|\.cargo/config\.toml|\.github/(pull_request_template\.md|workflows/[a-z-]+\.yml)|src/([a-z_]+|client_log/history(/(benchmark|tests))?)\.rs|data/smart-rolling-catalog\.json|routes/poe2-(early-access(-v0\.1\.0-keys)?|full-release-(overrides|late))\.json|route-packs/early-access(/1)?\.json|licenses/[a-zA-Z0-9_.-]+\.txt|docs/[a-z-]+\.md|docs/screenshots/(campaign-hud|permanent-rewards|smart-rolling|item-tools)\.jpg|docs/screenshots/(cemetery-hud|character-review|compare-gear|overlay-settings|smart-rolling-beta2|trade-comparables)\.png|packaging/([a-zA-Z-]+\.(ps1|iss)|qa/[a-zA-Z-]+\.ps1|Getting Started\.txt))$'
$credential = '(gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[A-Z0-9]{16}|AIza[A-Za-z0-9_-]{35}|-----BEGIN ([A-Z ]+ )?PRIVATE KEY-----|(?i)\b(password|client[_-]?secret|api[_-]?key|access[_-]?token)["'']?\s*[:=]\s*["''][^"''\s]{12,}["''])'
$privatePath = '(?i)[A-Z]:[/\\]+(?:Users[/\\]+(?!Example\b)|Dev[/\\]+|Games[/\\]+)|[A-Za-z0-9._%+-]+@gmail\.com'
$disallowed = 'forbidden private credential or physical machine path'
$errors = [Collections.Generic.List[string]]::new()
foreach ($ref in $Refs) {
    $entries = @(git ls-tree -r --name-only $ref)
    if ($LASTEXITCODE) { throw 'Unable to enumerate a requested Git tree.' }
    foreach ($path in $entries) {
        if ($path -notmatch $safePath) {
            $errors.Add("Unexpected path in $ref / $path")
            continue
        }
        # The scanner contains examples of credential patterns. Application data,
        # source, documentation, and CI configuration are all scanned normally.
        if ($path -eq 'packaging/Audit-Source.ps1') { continue }
        if ($path -like 'docs/screenshots/*') {
            $size = git cat-file -s "${ref}:$path"
            if ($LASTEXITCODE -or [long]$size -le 0 -or [long]$size -gt 1MB) {
                $errors.Add("$ref / $path has an invalid screenshot size.")
            }
            continue
        }
        $content = @(git show "${ref}:$path")
        if ($LASTEXITCODE) { throw "Could not read $path." }
        if ($content -match $credential -or $content -match $privatePath) {
            $errors.Add("$ref / $path contains a $disallowed")
        }
        if ($path -notlike 'licenses/*' -and $content -match '(?i)\d{4}/\d\d/\d\d .+\[INFO Client \d+\] #\w+:') {
            $errors.Add("$ref / $path contains a client chat line")
        }
    }
}
if ($errors.Count) { throw ($errors -join [Environment]::NewLine) }
Write-Host "Source audit passed for $($Refs.Count) Git tree(s)."
