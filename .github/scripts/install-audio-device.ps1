# Installs VB-CABLE, a virtual audio device, on a CI runner. Not for anyone's own PC.
# Sound played to its output comes back on its input. See docs/maintenance.md.
$ErrorActionPreference = 'Stop'

$url = 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip'
$sha256 = 'BC44E8974191A5A2427D6C979E2DAB08DBB09925F3F435DFA2F0BA3E45B6EB90'
$hardwareId = 'VBAudioVACWDM'
$folder = "$env:RUNNER_TEMP/vbcable"

$zip = "$folder.zip"
curl.exe --silent --show-error --fail --proto '=https' --retry 5 --retry-all-errors --output $zip $url
if ($LASTEXITCODE -ne 0) { throw "Could not download $url" }
$actual = (Get-FileHash -Algorithm SHA256 $zip).Hash
if ($actual -ne $sha256) { throw "$url is not the file that was reviewed: its SHA-256 is $actual" }
Expand-Archive -LiteralPath $zip -DestinationPath $folder
# Signed by Microsoft, so Windows needs no other certificate to accept it.
$signature = Get-AuthenticodeSignature "$folder/vbaudio_cable64_win10.cat"
"Signature: $($signature.Status), $($signature.SignerCertificate.Subject)"
if ($signature.Status -ne 'Valid' -or
  $signature.SignerCertificate.Subject -notmatch '^CN=Microsoft Windows Hardware Compatibility Publisher,') {
  throw 'The driver is not signed by Microsoft'
}
$inf = (Get-Item "$folder/vbMmeCable64_win10.inf").FullName

# What `devcon install` does. Windows has no command for it, and the runner has no devcon.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public static class RootDevice
{
    [StructLayout(LayoutKind.Sequential)]
    struct DeviceInfo { public int Size; public Guid Class; public uint Instance; public IntPtr Reserved; }

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid classGuid, IntPtr parent);

    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid classGuid,
        string description, IntPtr parent, uint flags, ref DeviceInfo device);

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref DeviceInfo device,
        uint property, byte[] value, int bytes);

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiCallClassInstaller(uint function, IntPtr set, ref DeviceInfo device);

    [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr parent, string hardwareId,
        string inf, uint flags, out bool reboot);

    const uint DICD_GENERATE_ID = 1, SPDRP_HARDWAREID = 1, DIF_REGISTERDEVICE = 0x19;
    const uint INSTALLFLAG_FORCE = 1, INSTALLFLAG_NONINTERACTIVE = 4;

    static void Check(bool worked, string step)
    {
        if (worked) return;
        int code = Marshal.GetLastWin32Error();
        throw new Win32Exception(code, $"{step} failed with 0x{code:X8}: {new Win32Exception(code).Message}");
    }

    /// Returns whether Windows asks for a restart.
    public static bool Install(string hardwareId, string inf)
    {
        var media = new Guid("4d36e96c-e325-11ce-bfc1-08002be10318");
        IntPtr set = SetupDiCreateDeviceInfoList(ref media, IntPtr.Zero);
        Check(set != new IntPtr(-1), "SetupDiCreateDeviceInfoList");
        var device = new DeviceInfo { Size = Marshal.SizeOf<DeviceInfo>() };
        Check(SetupDiCreateDeviceInfoW(set, "MEDIA", ref media, null, IntPtr.Zero,
            DICD_GENERATE_ID, ref device), "SetupDiCreateDeviceInfo");
        // A list of strings, each ending with a zero, and the list with another.
        byte[] ids = Encoding.Unicode.GetBytes(hardwareId + "\0\0");
        Check(SetupDiSetDeviceRegistryPropertyW(set, ref device, SPDRP_HARDWAREID, ids, ids.Length),
            "SetupDiSetDeviceRegistryProperty");
        Check(SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, ref device),
            "SetupDiCallClassInstaller");
        Check(UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hardwareId, inf,
            INSTALLFLAG_FORCE | INSTALLFLAG_NONINTERACTIVE, out bool reboot),
            "UpdateDriverForPlugAndPlayDevices");
        return reboot;
    }
}
'@
$reboot = [RootDevice]::Install($hardwareId, $inf)
"Installed. Windows asks for a restart: $reboot"

$device = Get-PnpDevice -Class MEDIA | Where-Object { $_.HardwareID -contains $hardwareId }
$device | Format-Table Status, Problem, FriendlyName | Out-Host
if ($device.Status -ne 'OK') { throw 'Windows did not start the device' }

$deadline = (Get-Date).AddSeconds(60)
do {
  if ((Get-Date) -gt $deadline) { throw 'Windows lists no input and output for the device' }
  Start-Sleep 1
  $endpoints = @(Get-PnpDevice -Class AudioEndpoint -Status OK -ErrorAction Ignore)
} until ($endpoints.Count -ge 2)
$endpoints | Format-Table Status, FriendlyName | Out-Host
