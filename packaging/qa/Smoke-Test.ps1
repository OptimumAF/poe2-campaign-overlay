param(
    [Parameter(Mandatory)][string]$Assets,
    [Parameter(Mandatory)][string]$Report,
    [switch]$CurrentProfile
)

$ErrorActionPreference = 'Stop'
$env:Path = "$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\WindowsPowerShell\v1.0"
$env:PSModulePath = Join-Path $PSHOME 'Modules'
$env:TEMP = (New-Item -ItemType Directory -Force -Path (Join-Path $Assets 'temp')).FullName
$env:TMP = $env:TEMP

function Record([string]$Message) {
    Add-Content -LiteralPath $Report -Value $Message -Encoding utf8
}

function Require($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Wait-For([scriptblock]$Test, [string]$Label) {
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        $value = & $Test
        if ($value) { return $value }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Label."
}

function Read-CampaignArea([string]$Progress) {
    if (-not (Test-Path -LiteralPath $Progress)) { return }
    $saved = Get-Content -LiteralPath $Progress -Raw | ConvertFrom-Json
    ($saved.routes | Where-Object { $_.route.family -eq 'poe2' -and $_.route.edition -eq 'full-release' }).area
}

function Run([string]$Path, [string[]]$Arguments) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -WindowStyle Hidden -Wait -PassThru
    Require ($process.ExitCode -eq 0) "Setup or uninstall failed ($($process.ExitCode))."
}

try {
    $identity = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    Require (-not $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) 'The test account needs to be a standard user.'
    if (-not $CurrentProfile) {
        Require (($env:USERNAME -like 'OverlayQA*') -and (-not (Test-Path (Join-Path $env:USERPROFILE '.cargo'))) -and (-not (Test-Path (Join-Path $env:USERPROFILE '.rustup')))) 'Expected a fresh user profile without Rust.'
    }
    Require (-not (Get-Command rustc,git -ErrorAction SilentlyContinue)) 'Developer tools are visible on the player PATH.'
    Require (-not (Test-Path (Join-Path $Assets 'Cargo.toml'))) 'The verification directory contains a source checkout.'
    if ($CurrentProfile) {
        Record 'Existing standard Windows profile. Rust and Git absent from the test PATH. This does not qualify as a fresh-profile test.'
    } else {
        Record 'Fresh standard Windows profile. Installer and fixture access only. Rust and Git absent from PATH.'
    }

    $installers = @(Get-ChildItem -LiteralPath $Assets -Filter '*-Setup.exe')
    Require ($installers.Count -eq 1) 'Expected exactly one released installer.'
    $setup = $installers[0].FullName
    foreach ($line in Get-Content -LiteralPath (Join-Path $Assets 'SHA256SUMS.txt')) {
        if ($line -notmatch '^([0-9a-f]{64})  ([\w.-]+)$') { throw 'Malformed checksum manifest.' }
        $expected = $Matches[1]
        $asset = Join-Path $Assets $Matches[2]
        Require ((Get-FileHash -LiteralPath $asset).Hash -ieq $expected) 'Downloaded artifact checksum mismatch.'
    }
    $zip = (Get-ChildItem -LiteralPath $Assets -Filter '*-Portable.zip').FullName
    $portable = Join-Path $Assets 'portable'
    Expand-Archive -LiteralPath $zip -DestinationPath $portable
    $portableExe = Join-Path $portable 'Campaign Overlay.exe'
    $files = @('Campaign Overlay.exe','Getting Started.txt','LICENSE.txt','THIRD-PARTY-NOTICES.txt','BUILD-INFO.txt')
    Require ($null -eq (Compare-Object ($files | Sort-Object) ((Get-ChildItem -LiteralPath $portable -Force).Name | Sort-Object))) 'Portable download was not the five-file allowlist.'
    $stream = [IO.File]::OpenRead($portableExe)
    try {
        $pe = [IO.BinaryReader]::new($stream)
        $stream.Position = 0x3c
        $stream.Position = $pe.ReadInt32() + 4
        Require ($pe.ReadUInt16() -eq 0x8664) 'Application executable is not x64.'
    } finally { $stream.Dispose() }

    Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TestWindow {
    public delegate bool Visitor(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] public static extern bool EnumWindows(Visitor callback, IntPtr data);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr window, Visitor callback, IntPtr data);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", EntryPoint="GetClassNameW", CharSet=CharSet.Unicode)] public static extern int Class(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr Value(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr SetText(IntPtr window, uint message, IntPtr wParam, string text);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode)] public static extern IntPtr Read(IntPtr window, uint message, IntPtr size, StringBuilder text, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", EntryPoint="PostMessageW")] public static extern bool Post(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
    public static string Text(IntPtr window) {
        var text = new StringBuilder(600);
        IntPtr result;
        Read(window, 0x000D, (IntPtr)text.Capacity, text, 2, 400, out result);
        return text.ToString();
    }
    public static IntPtr Find(uint pid, string title) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (pid == owner && IsWindowVisible(window) && Text(window) == title) { found = window; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static IntPtr TextChild(IntPtr parent, string value) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(parent, (window, data) => {
            if (Text(window) == value) { found = window; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static IntPtr EditChild(IntPtr parent) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(parent, (window, data) => {
            var cls = new StringBuilder(256);
            Class(window, cls, cls.Capacity);
            if (cls.ToString() == "Edit") { found = window; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@

    $registryPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{52D60D2C-BDAC-4B17-9ED1-4B7F859307E1}_is1'
    Require (-not (Test-Path $registryPath)) 'A registered install already exists in this profile.'
    $custom = Join-Path $Assets 'Game Drive Fixture\Campaign Overlay'
    Run $setup @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',('/DIR="{0}"' -f $custom))
    $exe = Join-Path $custom 'Campaign Overlay.exe'
    foreach ($file in $files) {
        Require ((Get-FileHash -LiteralPath (Join-Path $custom $file)).Hash -eq (Get-FileHash -LiteralPath (Join-Path $portable $file)).Hash) "Installed $file differs from the portable copy."
    }
    $uninstaller = (Get-ChildItem -LiteralPath $custom -Filter 'unins*.exe').FullName
    $appFiles = (Get-ChildItem -LiteralPath $custom -File -Force | Where-Object Name -NotMatch '^unins\d+\.(exe|dat|msg)$').Name
    Require ($null -eq (Compare-Object ($files | Sort-Object) ($appFiles | Sort-Object))) 'Unexpected file installed.'
    $programs = [Environment]::GetFolderPath('Programs')
    $menu = Join-Path $programs 'PoE 2 Campaign Overlay'
    $shortcut = Join-Path $menu 'Campaign Overlay.lnk'
    Require (Test-Path -LiteralPath $shortcut) 'The per-user Start menu shortcut is missing.'
    Require (Test-Path $registryPath) 'The per-user Apps entry is missing.'
    if ($CurrentProfile) {
        # The regular account may have a real Steam library. Point the test
        # shortcut at a missing fixture before launching it from Start.
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
        Require ($link.TargetPath -ieq $exe) 'The Start shortcut points outside the test install.'
        $link.Arguments = '--log "{0}"' -f (Join-Path $Assets 'missing\Client.txt')
        $link.Save()
    }
    Record 'Installer and portable checksums match. Installer used a custom path and created the user-specific entry and Start menu link.'

    Start-Process -FilePath $shortcut
    $app = Wait-For { Get-Process -Name 'Campaign Overlay' -ErrorAction SilentlyContinue | Where-Object Path -EQ $exe | Select-Object -First 1 } 'Start menu launch'
    $status = Wait-For { $h=[TestWindow]::Find($app.Id, 'PoE 2 Campaign Overlay'); if($h -ne [IntPtr]::Zero){$h} } 'readiness window'
    [void](Wait-For { [TestWindow]::TextChild($status, 'Game log not found') -ne [IntPtr]::Zero } 'missing-log state')

    $fixture = Join-Path (New-Item -ItemType Directory -Path (Join-Path $Assets 'Synthetic Logs')).FullName 'Client.txt'
    'Synthetic fixture' | Set-Content -LiteralPath $fixture -Encoding ascii
    [void][TestWindow]::Post($status, 0x0111, [IntPtr]201, [IntPtr]::Zero)
    $picker = Wait-For { $h=[TestWindow]::Find($app.Id, 'Select the Path of Exile 2 client log'); if($h -ne [IntPtr]::Zero){$h} } 'Client.txt picker'
    $fileControl = [TestWindow]::GetDlgItem($picker, 0x047c)
    if ($fileControl -eq [IntPtr]::Zero) { $fileControl = [TestWindow]::GetDlgItem($picker, 0x0480) }
    if ($fileControl -eq [IntPtr]::Zero) { $fileControl = [TestWindow]::EditChild($picker) }
    Require ($fileControl -ne [IntPtr]::Zero) 'Native file-name control could not be located.'
    [void][TestWindow]::SetText($fileControl, 0x000C, [IntPtr]::Zero, $fixture)
    [void][TestWindow]::Post($picker, 0x0111, [IntPtr]1, [TestWindow]::GetDlgItem($picker, 1))
    [void](Wait-For { [TestWindow]::TextChild($status, 'Waiting for PoE 2') -ne [IntPtr]::Zero } 'waiting state after log selection')
    $logPreference = Join-Path $custom 'log-settings.json'
    Require ((Get-Content -LiteralPath $logPreference -Raw | ConvertFrom-Json) -eq $fixture) 'Selected log path was not persisted.'
    # Full Release starts tracking at the end of the selected log. Append
    # the first zone and character after the native picker has finished.
    $progress = Join-Path $custom 'progress.full-release._.json'
    @(
        '2026/01/01 00:00:01 10 3ef23348 [INFO Client 42] : Example_Ranger (Ranger) is now level 2'
        '2026/01/01 00:00:02 11 3ef23348 [DEBUG Client 42] Generating level 2 area "G1_2" with seed 1'
        '2026/01/01 00:00:03 12 3ef23348 [INFO Client 42] : Example_Ranger has received +10% to [Resistances|Cold Resistance].'
    ) | Add-Content -LiteralPath $fixture -Encoding ascii
    [void](Wait-For { (Read-CampaignArea $progress) -eq 'clearfell' } 'fixture route progress')
    '2026/01/01 00:00:04 13 3ef23348 [DEBUG Client 42] Generating level 4 area "G1_4" with seed 1' | Add-Content -LiteralPath $fixture -Encoding ascii
    [void](Wait-For { (Read-CampaignArea $progress) -eq 'grelwood' } 'live fixture area transition')
    Require ((Get-Content -LiteralPath $progress -Raw | ConvertFrom-Json).observed_rewards.example_ranger.claimed -contains 'beira') 'Fixture Beira grant was not saved.'
    [void][TestWindow]::Post($status, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Require ($app.WaitForExit(8000)) 'Overlay did not close from readiness window.'
    Record 'Start menu launch showed missing-log state. File picker recovered to waiting state. Synthetic log followed two zones and observed the live Beira fixture.'

    $rewards = Join-Path $custom 'rewards.full-release._.json'
    $claims = Join-Path $custom 'reward-claims.full-release._.json'
    $checklist = Start-Process -FilePath (Join-Path $menu 'Permanent Rewards.lnk') -PassThru
    $rewardApp = Wait-For { Get-Process -Name 'Campaign Overlay' -ErrorAction SilentlyContinue | Where-Object Path -EQ $exe | Select-Object -First 1 } 'Permanent Rewards launch'
    $dialog = Wait-For { $h=[TestWindow]::Find($rewardApp.Id, 'Campaign Overlay Settings'); if($h -ne [IntPtr]::Zero){$h} } 'Permanent Rewards window'
    $selector = [TestWindow]::GetDlgItem($dialog, 101)
    function Choose([string]$Character) {
        [void][TestWindow]::SetText($selector, 0x000C, [IntPtr]::Zero, $Character)
        [void][TestWindow]::Value($dialog, 0x0111, [IntPtr]102, [TestWindow]::GetDlgItem($dialog, 102))
    }
    Choose 'Example_Ranger'
    Require ([TestWindow]::Value([TestWindow]::GetDlgItem($dialog, 120), 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero) -eq [IntPtr]1) 'Ranger did not show detected Beira.'
    [void][TestWindow]::Value($dialog, 0x0111, [IntPtr]121, [TestWindow]::GetDlgItem($dialog, 121))
    Choose 'Example_Monk'
    Require ([TestWindow]::Value([TestWindow]::GetDlgItem($dialog, 120), 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero) -eq [IntPtr]0) 'Ranger reward leaked to Monk.'
    [void][TestWindow]::Value($dialog, 0x0111, [IntPtr]122, [TestWindow]::GetDlgItem($dialog, 122))
    [void][TestWindow]::Post($dialog, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Require ($rewardApp.WaitForExit(8000)) 'Checklist did not close.'
    $saved = Get-Content -LiteralPath $claims -Raw | ConvertFrom-Json
    Require ($saved.example_ranger.rewards.crowbell.checked -eq $true) 'Ranger manual progress missing.'
    Require ($saved.example_monk.rewards.gembloom.checked -eq $true) 'Monk manual progress missing.'
    Record 'Two character checklists saved independently through the installed Start menu entry.'

    $resume = Start-Process -FilePath $exe -ArgumentList ('--log "{0}"' -f $fixture) -PassThru
    $ready = Wait-For { $h=[TestWindow]::Find($resume.Id, 'PoE 2 Campaign Overlay'); if($h -ne [IntPtr]::Zero){$h} } 'release restart'
    [void](Wait-For { [TestWindow]::TextChild($ready, 'Waiting for PoE 2') -ne [IntPtr]::Zero } 'restart log readiness')
    '2026/01/01 00:00:06 15 3ef23348 [DEBUG Client 42] Generating level 67 area "G_Endgame_Town" with seed 1' | Add-Content -LiteralPath $fixture -Encoding ascii
    [void](Wait-For { (Read-CampaignArea $progress) -eq 'ziggurat-refuge' } 'final town after restart')
    [void][TestWindow]::Post($ready, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Require ($resume.WaitForExit(8000)) 'Endgame fixture did not close.'
    Record 'New Full Release profile resumed and followed a live synthetic event to the Ziggurat Refuge.'

    $savedFiles = @($progress,$rewards,$claims,$logPreference)
    $before = Get-FileHash -LiteralPath $savedFiles
    Run $setup @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART')
    foreach ($hash in $before) { Require ((Get-FileHash -LiteralPath $hash.Path).Hash -eq $hash.Hash) 'An in-place update changed saved data.' }
    Run $uninstaller @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART')
    Require ((-not (Test-Path -LiteralPath $exe)) -and (-not (Test-Path -LiteralPath $shortcut))) 'Uninstall did not remove app and shortcut.'
    foreach ($hash in $before) { Require ((Get-FileHash -LiteralPath $hash.Path).Hash -eq $hash.Hash) 'Uninstall altered player data.' }
    Record 'In-place update remembered the custom folder. Uninstall removed program and shortcut and kept saves.'

    $legacy = (New-Item -ItemType Directory -Path (Join-Path $Assets 'Legacy Games Fixture\Campaign Overlay')).FullName
    Copy-Item -LiteralPath $portableExe -Destination (Join-Path $legacy 'Campaign Overlay.exe')
    '{"area":"g1_4","follow":false,"tasks_locked":true}' | Set-Content -LiteralPath (Join-Path $legacy 'progress.json') -Encoding ascii
    '{"active":"example_monk","characters":{"example_monk":{"name":"Example_Monk","claimed":["crowbell"]}}}' | Set-Content -LiteralPath (Join-Path $legacy 'rewards.json') -Encoding ascii
    '{"backdrop":"transparent","pin":false}' | Set-Content -LiteralPath (Join-Path $legacy 'overlay-settings.json') -Encoding ascii
    '{"build":null,"character":"Example_Monk","level":5}' | Set-Content -LiteralPath (Join-Path $legacy 'build-link.json') -Encoding ascii
    $legacyHashes = Get-FileHash -LiteralPath (Get-ChildItem -LiteralPath $legacy -Filter '*.json').FullName
    Run $setup @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',('/DIR="{0}"' -f $legacy))
    foreach ($hash in $legacyHashes) { Require ((Get-FileHash -LiteralPath $hash.Path).Hash -eq $hash.Hash) 'Install into the legacy side-by-side layout overwrote state.' }
    $legacyApp = Start-Process -FilePath (Join-Path $legacy 'Campaign Overlay.exe') -ArgumentList '--rewards' -PassThru
    $legacyDialog = Wait-For { $h=[TestWindow]::Find($legacyApp.Id, 'Campaign Overlay Settings'); if($h -ne [IntPtr]::Zero){$h} } 'legacy checklist launch'
    Require ([TestWindow]::Text([TestWindow]::GetDlgItem($legacyDialog, 101)) -eq 'Example_Monk') 'Legacy selected character is missing.'
    Require ([TestWindow]::Value([TestWindow]::GetDlgItem($legacyDialog, 121), 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero) -eq [IntPtr]1) 'Legacy manual reward was not loaded.'
    [void][TestWindow]::Post($legacyDialog, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Require ($legacyApp.WaitForExit(8000)) 'Legacy checklist did not close.'
    $legacyUninstaller = (Get-ChildItem -LiteralPath $legacy -Filter 'unins*.exe').FullName
    Run $legacyUninstaller @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART')
    Require (-not (Test-Path $registryPath)) 'Test uninstall did not remove its Apps registration.'
    Record 'Legacy unmanaged install with saves beside the executable upgraded in place and read the prior character and check.'
    Record 'PACKAGE SMOKE PASSED. The campaign data was a fixture. No live game client was used.'
    exit 0
} catch {
    Record ("FAIL: " + $_.Exception.Message + " at line " + $_.InvocationInfo.ScriptLineNumber)
    exit 1
}
