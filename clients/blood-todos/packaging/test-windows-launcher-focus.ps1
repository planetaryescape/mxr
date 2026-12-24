param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$Rounds = 3
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class FocusProbe {
    [StructLayout(LayoutKind.Sequential)] struct MouseInput { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct KeyInput { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Explicit)] struct InputUnion { [FieldOffset(0)] public MouseInput mouse; [FieldOffset(0)] public KeyInput key; }
    [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public InputUnion u; }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint type);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [StructLayout(LayoutKind.Sequential)] struct Point { public int x, y; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string cls, string title);

    public static IntPtr Window(string title) { return FindWindowW("BloodUiWindowClass", title); }

    static void Send(Input input) {
        if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(Input))) != 1)
            throw new InvalidOperationException("SendInput failed: " + Marshal.GetLastWin32Error());
    }

    static void Key(ushort vk, bool up) {
        var i = new Input { type = 1 };
        i.u.key = new KeyInput { vk = vk, scan = (ushort)MapVirtualKeyW(vk, 0), flags = up ? 2u : 0u };
        Send(i);
    }

    public static void Chord(params int[] keys) {
        foreach (var k in keys) Key((ushort)k, false);
        for (int n = keys.Length - 1; n >= 0; n--) Key((ushort)keys[n], true);
    }

    public static void Click(IntPtr target, int x, int y) {
        var hit = WindowFromPoint(new Point { x = x, y = y });
        if (hit != target)
            throw new InvalidOperationException("Window " + hit + " covers the point to click on window " + target);
        SetCursorPos(x, y);
        foreach (var f in new uint[] { 2, 4 }) {
            var i = new Input { type = 0 };
            i.u.mouse = new MouseInput { flags = f };
            Send(i);
        }
    }
}
'@

$mainTitle = 'Email To-Dos'
$launcherTitle = 'Email To-Dos Quick Launcher'
$script:failures = 0

function Get-State {
    $front = [FocusProbe]::GetForegroundWindow()
    $launcher = [FocusProbe]::Window($launcherTitle)
    $name = switch ($front) {
        $launcher { 'launcher'; break }
        ([FocusProbe]::Window($mainTitle)) { 'main'; break }
        $other.Handle { 'other app'; break }
        default { "window $front" }
    }
    $shown = if ([FocusProbe]::IsWindowVisible($launcher)) { 'shown' } else { 'hidden' }
    "$name, launcher $shown"
}

function Wait-State([string]$Expected, [int]$TimeoutMs = 4000) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $since = $null
    while ($clock.ElapsedMilliseconds -lt $TimeoutMs) {
        [Windows.Forms.Application]::DoEvents()
        if ((Get-State) -eq $Expected) {
            if ($null -eq $since) { $since = $clock.ElapsedMilliseconds }
            if ($clock.ElapsedMilliseconds - $since -ge 400) { return $true }
        } else {
            $since = $null
        }
        Start-Sleep -Milliseconds 15
    }
    $false
}

function Assert-State([string]$Step, [string]$Expected) {
    if (Wait-State $Expected) {
        Write-Host "PASS  $Step"
    } else {
        $script:failures++
        Write-Host "FAIL  ${Step}: expected '$Expected', got '$(Get-State)'"
    }
}

function Send-Shortcut { [FocusProbe]::Chord(0x11, 0x12, 0x10, 0x54) }
function Send-Escape { [FocusProbe]::Chord(0x1B) }
function Reset-Launcher {
    if ([FocusProbe]::IsWindowVisible([FocusProbe]::Window($launcherTitle))) {
        Send-Shortcut
        Start-Sleep -Milliseconds 600
    }
}
function Show-Other {
    $other.TopMost = $true
    $other.Activate()
    [Windows.Forms.Application]::DoEvents()
    [FocusProbe]::Click($other.Handle, $other.Left + 60, $other.Top + 12)
    $null = Wait-State 'other app, launcher hidden'
    $other.TopMost = $false
}

$prefsRoot = Join-Path ([IO.Path]::GetTempPath()) ("email-todos-focus-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $prefsRoot | Out-Null
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path $Exe).Path)
$start.UseShellExecute = $false
$start.EnvironmentVariables['APPDATA'] = $prefsRoot
$start.EnvironmentVariables['MXR_DAEMON_ADDR'] = 'tcp://127.0.0.1:9'
$start.EnvironmentVariables['MXR_BIN'] = 'mxr-not-installed.exe'

$other = [Windows.Forms.Form]@{ Text = 'Other app'; StartPosition = 'Manual'; Left = 0; Top = 0; Width = 320; Height = 200 }
$app = $null
try {
    $other.Show()
    $app = [Diagnostics.Process]::Start($start)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not [FocusProbe]::IsWindowVisible([FocusProbe]::Window($mainTitle))) {
        if ($app.HasExited) { throw "Email To-Dos exited with code $($app.ExitCode)" }
        if ($clock.ElapsedMilliseconds -gt 20000) { throw 'Email To-Dos did not open its main window' }
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 1500

    Show-Other
    Assert-State 'another app is in front' 'other app, launcher hidden'
    foreach ($round in 1..$Rounds) {
        Send-Shortcut
        Assert-State "shortcut over another app gives the launcher focus ($round)" 'launcher, launcher shown'
        Send-Escape
        Assert-State "Esc returns focus to the other app ($round)" 'other app, launcher hidden'
        Reset-Launcher
    }

    Send-Shortcut
    $null = Wait-State 'launcher, launcher shown'
    [FocusProbe]::Chord(0x11, 0x0D)
    Assert-State 'Full app brings the main window forward' 'main, launcher hidden'
    Reset-Launcher

    foreach ($round in 1..$Rounds) {
        Send-Shortcut
        Assert-State "shortcut over the main window gives the launcher focus ($round)" 'launcher, launcher shown'
        Send-Escape
        Assert-State "Esc returns focus to the main window ($round)" 'main, launcher hidden'
        Reset-Launcher
    }

    Send-Shortcut
    $null = Wait-State 'launcher, launcher shown'
    $other.TopMost = $true
    Assert-State 'uncovering another app leaves the launcher in front' 'launcher, launcher shown'
    [FocusProbe]::Click($other.Handle, $other.Left + 60, $other.Top + 12)
    Assert-State 'clicking another app leaves the launcher open' 'other app, launcher shown'
    Send-Shortcut
    Assert-State 'closing the launcher does not take focus from that app' 'other app, launcher hidden'
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit(5000) | Out-Null }
    $other.Dispose()
    Remove-Item $prefsRoot -Recurse -Force -ErrorAction SilentlyContinue
}

if ($script:failures -gt 0) {
    Write-Host "$($script:failures) focus check(s) failed"
    exit 1
}
Write-Host 'Quick Launcher focus checks passed'
