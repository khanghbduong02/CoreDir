# Opens a folder in a new File Explorer window and measures time until the
# status bar reports the expected item count, plus Explorer's memory.
# Prints one JSON line on stdout.
param(
    [Parameter(Mandatory = $true)][string]$Path,
    [Parameter(Mandatory = $true)][int]$Count,
    [int]$TimeoutMs = 90000,
    [switch]$NoClose
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class CoreDirWin {
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hWnd);
}
"@

function Get-NumberTokens([string]$s) {
    $tokens = @()
    if (-not $s) { return $tokens }
    foreach ($m in [regex]::Matches($s, '[0-9][0-9\.,\s\u00A0\u202F]*')) {
        $digits = ($m.Value -replace '[^0-9]', '')
        if ($digits.Length -gt 0) { $tokens += [int64]$digits }
    }
    return $tokens
}

function Get-WindowPrivateWs([int]$procId) {
    try {
        $rows = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "Name='explorer'" -ErrorAction Stop
        foreach ($r in @($rows)) {
            if ([int]$r.IDProcess -eq $procId) { return [int64]$r.WorkingSetPrivate }
        }
    } catch {}
    try {
        return [int64](Get-Process -Id $procId -ErrorAction Stop).PrivateMemorySize64
    } catch { return [int64]0 }
}

$path = (Resolve-Path -LiteralPath $Path).Path
$shell = New-Object -ComObject Shell.Application
$before = @{}
foreach ($w in @($shell.Windows())) {
    try { $before[[int64]$w.HWND] = $true } catch {}
}
$beforePid = @(Get-Process explorer -ErrorAction SilentlyContinue | ForEach-Object { [int]$_.Id })

$sw = [Diagnostics.Stopwatch]::StartNew()
$shell.Open($path)

# 1) Find the new Explorer window handle.
$hwnd = [int64]0
$deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
while ([DateTime]::UtcNow -lt $deadline) {
    foreach ($w in @($shell.Windows())) {
        try {
            $h = [int64]$w.HWND
            if ($h -ne 0 -and -not $before.ContainsKey($h)) { $hwnd = $h; break }
        } catch {}
    }
    if ($hwnd -ne 0) { break }
    Start-Sleep -Milliseconds 3
}
if ($hwnd -eq 0) {
    [pscustomobject]@{ ok = $false; error = 'new Explorer window did not appear'; open_ms = 0 } | ConvertTo-Json -Compress
    exit 1
}

# 2) Wait until the status bar reports the expected item count.
$el = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$hwnd)
$sbCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::StatusBar)
$allCond = [System.Windows.Automation.Condition]::TrueCondition
$ready = $false
$readyText = ''
while ([DateTime]::UtcNow -lt $deadline) {
    $sb = $null
    try { $sb = $el.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $sbCond) } catch {}
    if ($sb -ne $null) {
        $items = @()
        try {
            $items = @($sb.FindAll([System.Windows.Automation.TreeScope]::Subtree, $allCond))
        } catch {}
        foreach ($it in $items) {
            $name = ''
            try { $name = $it.Current.Name } catch {}
            if (-not $name) { continue }
            foreach ($tok in (Get-NumberTokens $name)) {
                if ($tok -eq $Count) { $ready = $true; $readyText = $name; break }
            }
            if ($ready) { break }
        }
        if (-not $ready) {
            $sbName = ''
            try { $sbName = $sb.Current.Name } catch {}
            foreach ($tok in (Get-NumberTokens $sbName)) {
                if ($tok -eq $Count) { $ready = $true; $readyText = $sbName; break }
            }
        }
    }
    if ($ready) { break }
    Start-Sleep -Milliseconds 5
}
$sw.Stop()
$openMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)

# 3) Let the window settle briefly, then sample memory.
Start-Sleep -Milliseconds 200
$procId = [uint32]0
[void][CoreDirWin]::GetWindowThreadProcessId([IntPtr]$hwnd, [ref]$procId)
$wsAfter = Get-WindowPrivateWs ([int]$procId)
$commit = [int64]0
try { $commit = [int64](Get-Process -Id $procId -ErrorAction Stop).PrivateMemorySize64 } catch {}
$sameProcess = $beforePid -contains ([int]$procId)

if (-not $NoClose) {
    [void][CoreDirWin]::PostMessage([IntPtr]$hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    $closeDeadline = [DateTime]::UtcNow.AddSeconds(10)
    while ([DateTime]::UtcNow -lt $closeDeadline -and [CoreDirWin]::IsWindow([IntPtr]$hwnd)) { Start-Sleep -Milliseconds 20 }
}

[pscustomobject]@{
    ok               = $ready
    open_ms          = $openMs
    ready_text       = $readyText
    pid              = [int]$procId
    same_process     = [bool]$sameProcess
    private_ws_bytes = $wsAfter
    private_commit_bytes = $commit
    hwnd             = $hwnd
} | ConvertTo-Json -Compress
if (-not $ready) { exit 2 }
