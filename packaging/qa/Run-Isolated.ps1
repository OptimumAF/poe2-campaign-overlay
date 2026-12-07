param(
    [Parameter(Mandatory)][string]$Assets,
    [Parameter(Mandatory)][string]$TestScript
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'Run this profile provisioning script on a disposable Windows GitHub runner.'
}

$case = (New-Item -ItemType Directory -Path (Join-Path $PWD ('package-only-' + [Guid]::NewGuid().ToString('N')))).FullName
$assetsPath = (Resolve-Path -LiteralPath $Assets).Path
Copy-Item -Path (Join-Path $assetsPath '*') -Destination $case
Copy-Item -LiteralPath (Resolve-Path -LiteralPath $TestScript).Path -Destination (Join-Path $case 'Smoke-Test.ps1')
$name = 'OverlayQA' + [Guid]::NewGuid().ToString('N').Substring(0, 6)
$password = ConvertTo-SecureString (-join ('X7!z', [Guid]::NewGuid().ToString('N'))) -AsPlainText -Force
$user = New-LocalUser -Name $name -Password $password -Description 'Disposable campaign overlay package test'
Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
$grant = '*' + $user.SID.Value + ':(OI)(CI)M'
icacls $case /grant $grant | Out-Null
if ($LASTEXITCODE) { throw 'Could not grant the test profile access to its artifact directory.' }
$cred = [PSCredential]::new((Join-Path $env:COMPUTERNAME $name), $password)
$script = Join-Path $case 'Smoke-Test.ps1'
$report = Join-Path $case 'result.txt'
$args = @('-NoLogo', '-NoProfile', '-NonInteractive', '-File', ('"{0}"' -f $script), '-Assets', ('"{0}"' -f $case), '-Report', ('"{0}"' -f $report))
$guest = Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -Credential $cred -LoadUserProfile -WorkingDirectory $case -ArgumentList $args -WindowStyle Hidden -PassThru
if (-not $guest.WaitForExit(300000)) { throw 'The isolated package smoke test timed out.' }
if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report }
if ($guest.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $report) -or (Get-Content -LiteralPath $report -Raw) -notmatch 'PACKAGE SMOKE PASSED') {
    throw "Fresh profile package smoke failed ($($guest.ExitCode))."
}
