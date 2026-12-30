param(
  [Parameter(Mandatory = $true)]
  [string]$ExePath,
  [Parameter(Mandatory = $true)]
  [string]$IcoPath
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $ExePath)) { throw "Executable not found: $ExePath" }
if (-not (Test-Path $IcoPath)) { throw "Icon file not found: $IcoPath" }

$cs = @"
using System;
using System.IO;
using System.Runtime.InteropServices;

public static class PeIconPatcher {
  private const uint RT_ICON = 3;
  private const uint RT_GROUP_ICON = 14;
  private const ushort LANG_EN_US = 1033;

  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  private static extern IntPtr BeginUpdateResourceW(string pFileName, bool bDeleteExistingResources);

  [DllImport("kernel32.dll", SetLastError = true)]
  private static extern bool UpdateResourceW(IntPtr hUpdate, IntPtr lpType, IntPtr lpName, ushort wLanguage, byte[] lpData, uint cbData);

  [DllImport("kernel32.dll", SetLastError = true)]
  private static extern bool EndUpdateResourceW(IntPtr hUpdate, bool fDiscard);

  public static int Patch(string exePath, string icoPath) {
    byte[] ico = File.ReadAllBytes(icoPath);
    if (ico.Length < 6) throw new InvalidDataException("ICO file too small.");
    ushort reserved = BitConverter.ToUInt16(ico, 0);
    ushort type = BitConverter.ToUInt16(ico, 2);
    ushort count = BitConverter.ToUInt16(ico, 4);
    if (reserved != 0 || type != 1 || count == 0)
      throw new InvalidDataException("Invalid ICO header.");

    // Build GRPICONDIR payload: 6-byte header + count * 14-byte GRPICONDIRENTRY
    byte[] grp = new byte[6 + count * 14];
    BitConverter.GetBytes((ushort)0).CopyTo(grp, 0);
    BitConverter.GetBytes((ushort)1).CopyTo(grp, 2);
    BitConverter.GetBytes(count).CopyTo(grp, 4);

    IntPtr hUpdate = BeginUpdateResourceW(exePath, false);
    if (hUpdate == IntPtr.Zero)
      throw new InvalidOperationException("BeginUpdateResourceW failed: Win32 error " + Marshal.GetLastWin32Error());

    bool committed = false;
    try {
      for (int i = 0; i < count; i++) {
        int srcOff = 6 + i * 16;
        int dstOff = 6 + i * 14;
        if (srcOff + 16 > ico.Length) throw new InvalidDataException("Truncated ICO directory entry " + i);

        uint bytesInRes = BitConverter.ToUInt32(ico, srcOff + 8);
        uint imageOffset = BitConverter.ToUInt32(ico, srcOff + 12);
        if ((long)imageOffset + bytesInRes > ico.Length)
          throw new InvalidDataException("Truncated ICO image payload " + i);

        byte[] payload = new byte[bytesInRes];
        Buffer.BlockCopy(ico, (int)imageOffset, payload, 0, (int)bytesInRes);

        ushort iconId = (ushort)(i + 1);
        if (!UpdateResourceW(hUpdate, (IntPtr)RT_ICON, (IntPtr)iconId, LANG_EN_US, payload, (uint)payload.Length))
          throw new InvalidOperationException("UpdateResourceW RT_ICON #" + iconId + " failed: Win32 error " + Marshal.GetLastWin32Error());

        // Copy first 12 bytes of ICONDIRENTRY (width, height, colorCount, reserved, planes, bitCount, bytesInRes)
        Buffer.BlockCopy(ico, srcOff, grp, dstOff, 12);
        BitConverter.GetBytes(iconId).CopyTo(grp, dstOff + 12);
      }

      if (!UpdateResourceW(hUpdate, (IntPtr)RT_GROUP_ICON, (IntPtr)1, LANG_EN_US, grp, (uint)grp.Length))
        throw new InvalidOperationException("UpdateResourceW RT_GROUP_ICON #1 failed: Win32 error " + Marshal.GetLastWin32Error());

      if (!EndUpdateResourceW(hUpdate, false))
        throw new InvalidOperationException("EndUpdateResourceW failed: Win32 error " + Marshal.GetLastWin32Error());

      committed = true;
      return count;
    } finally {
      if (!committed && hUpdate != IntPtr.Zero) {
        EndUpdateResourceW(hUpdate, true);
      }
    }
  }
}
"@

Add-Type -TypeDefinition $cs -Language CSharp
$resolvedExe = (Resolve-Path $ExePath).Path
$resolvedIco = (Resolve-Path $IcoPath).Path
$patchedCount = [PeIconPatcher]::Patch($resolvedExe, $resolvedIco)
Write-Host "Embedded $patchedCount icon frames from $resolvedIco into $resolvedExe"
