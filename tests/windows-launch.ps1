# Run against the built Windows EXE. --demo isolates every operation from USB.
param([Parameter(Mandatory=$true)][string]$Path)
$ErrorActionPreference = 'Stop'
# A cold start or a file scan on a hosted runner can delay the first window.
$timeoutMs = 15000
$exe=(Resolve-Path -LiteralPath $Path).Path
if (-not ('DapWindowTest' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class DapWindowTest {
    delegate bool Callback(IntPtr h,IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback f,IntPtr param);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder name,int n);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int id);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
    public static IntPtr Find(int pid) {
        IntPtr found=IntPtr.Zero;
        EnumWindows(delegate (IntPtr h,IntPtr p) {
            uint id; GetWindowThreadProcessId(h,out id);
            if (id != pid) return true;
            var name=new StringBuilder(128); GetClassName(h,name,128);
            if(name.ToString()!="DapLinkSwitch.Desktop")return true;
            found=h;return false;
        },IntPtr.Zero);
        return found;
    }
    public static bool Enabled(IntPtr h,int id) {
        var child=GetDlgItem(h,id);
        return child!=IntPtr.Zero && IsWindowEnabled(child);
    }
}
'@
}
function Wait-DapUi([scriptblock]$Test,[string]$What) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        if($app.HasExited){throw "EXE closed during $What (exit $($app.ExitCode))"}
        if (& $Test){return}
        Start-Sleep -Milliseconds 40
    } while ($timer.ElapsedMilliseconds -lt $timeoutMs)
    throw "Timeout waiting for $What"
}
$app=Start-Process -FilePath $exe -WindowStyle Hidden -PassThru -ArgumentList '--demo'
try {
    Wait-DapUi { [DapWindowTest]::Find($app.Id) -ne [IntPtr]::Zero } 'desktop window'
    $h=[DapWindowTest]::Find($app.Id)
    Wait-DapUi { [DapWindowTest]::Enabled($h,202) -and ![DapWindowTest]::Enabled($h,201) } 'initial Trident state'
    [void][DapWindowTest]::PostMessage([DapWindowTest]::GetDlgItem($h,202),0xf5,0,0)
    Wait-DapUi { [DapWindowTest]::Enabled($h,301) -and [DapWindowTest]::Enabled($h,201) -and ![DapWindowTest]::Enabled($h,202) } 'Central state'
    [void][DapWindowTest]::PostMessage([DapWindowTest]::GetDlgItem($h,301),0xf5,0,0)
    Wait-DapUi { [DapWindowTest]::Enabled($h,202) -and ![DapWindowTest]::Enabled($h,201) } 'undo'
    [void][DapWindowTest]::PostMessage($h,0x10,0,0)
    if (!$app.WaitForExit($timeoutMs) -or $app.ExitCode -ne 0){throw 'Close failed'}
    Write-Output 'PASS standalone demo window, switching, undo and close'
} finally {
    if(!$app.HasExited -and $app.Path -eq $exe){Stop-Process -InputObject $app}
}
