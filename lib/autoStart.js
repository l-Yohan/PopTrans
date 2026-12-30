const path = require('path');
const { execFile } = require('child_process');

const RUN_SUBKEY = 'Software\\Microsoft\\Windows\\CurrentVersion\\Run';
const APPROVED_SUBKEY = 'Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run';
const VALUE_NAME = 'PopTrans';
const LEGACY_VALUE_NAMES = [
  'WinBob',
  'electron.app.Electron',
  'electron.app.WinBob',
  'electron.app.winbob-translator',
  'electron.app.PopTrans',
  'electron.app.poptrans-translator'
];

function buildExpectedCommand({ isPackaged, execPath, rootDir }) {
  const cleanExec = path.resolve(String(execPath || ''));
  if (isPackaged) {
    return `"${cleanExec}" --autostart`;
  }
  const cleanRoot = path.resolve(String(rootDir || '')).replace(/[\\/]+$/, '');
  return `"${cleanExec}" "${cleanRoot}" --autostart`;
}

const PS_SCRIPT = `
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$action = $env:POPTRANS_AS_ACTION
$enable = ($env:POPTRANS_AS_ENABLE -eq '1')
$configFlag = $env:POPTRANS_AS_CONFIG
$expectedCmd = $env:POPTRANS_AS_CMD
$execPath = $env:POPTRANS_AS_EXEC
$legacyExec = $env:POPTRANS_AS_LEGACY_EXEC
$rootDir = $env:POPTRANS_AS_ROOT
$valueName = $env:POPTRANS_AS_VALUE_NAME
$runSubKey = $env:POPTRANS_AS_RUN_KEY
$approvedSubKey = $env:POPTRANS_AS_APPROVED_KEY
$legacyNames = @($env:POPTRANS_AS_LEGACY -split '\\|' | Where-Object { $_ })

function Test-MatchesPopTrans([string]$val) {
  if ([string]::IsNullOrWhiteSpace($val)) { return $false }
  $v = $val.Trim()
  if (-not [string]::IsNullOrWhiteSpace($execPath) -and $v.IndexOf($execPath, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    return $true
  }
  if (-not [string]::IsNullOrWhiteSpace($legacyExec) -and $v.IndexOf($legacyExec, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    return $true
  }
  if (-not [string]::IsNullOrWhiteSpace($rootDir) -and $v.IndexOf($rootDir, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    return $true
  }
  return $false
}

function Test-ApprovedDisabled($approvedKey, [string]$name) {
  if ($null -eq $approvedKey) { return $false }
  $bytes = $approvedKey.GetValue($name, $null)
  if ($bytes -is [byte[]] -and $bytes.Length -gt 0 -and (($bytes[0] -band 1) -eq 1)) {
    return $true
  }
  return $false
}

function Remove-MatchingLegacy($runKey, $approvedKey) {
  $cleaned = @()
  $anyDisabled = $false
  if ($null -eq $runKey) {
    return @{ cleaned = $cleaned; anyDisabled = $false }
  }
  foreach ($ln in $legacyNames) {
    $lv = $runKey.GetValue($ln, $null)
    if ($null -ne $lv -and (Test-MatchesPopTrans ([string]$lv))) {
      if (Test-ApprovedDisabled $approvedKey $ln) {
        $anyDisabled = $true
      }
      $runKey.DeleteValue($ln, $false)
      if ($null -ne $approvedKey) {
        $approvedKey.DeleteValue($ln, $false)
      }
      $cleaned += $ln
    }
  }
  return @{ cleaned = $cleaned; anyDisabled = $anyDisabled }
}

$writable = ($action -eq 'set' -or $action -eq 'reconcile')
$runKey = $null
$approvedKey = $null

try {
  if ($writable) {
    $runKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($runSubKey, $true)
    $approvedKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($approvedSubKey, $true)
  } else {
    $runKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($runSubKey, $false)
    $approvedKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($approvedSubKey, $false)
  }

  $currentRaw = if ($null -ne $runKey) { $runKey.GetValue($valueName, $null) } else { $null }
  $currentCmd = if ($null -ne $currentRaw) { ([string]$currentRaw).Trim() } else { '' }
  $hasCurrent = -not [string]::IsNullOrWhiteSpace($currentCmd)
  $disabledBySystem = Test-ApprovedDisabled $approvedKey $valueName

  $matchingLegacy = @()
  if ($null -ne $runKey) {
    foreach ($ln in $legacyNames) {
      $lv = $runKey.GetValue($ln, $null)
      if ($null -ne $lv -and (Test-MatchesPopTrans ([string]$lv))) {
        $matchingLegacy += $ln
      }
    }
  }
  $hasLegacy = ($matchingLegacy.Count -gt 0)

  if ($action -eq 'status') {
    $matchesExpected = ($hasCurrent -and [string]::Equals($currentCmd, $expectedCmd, [StringComparison]::OrdinalIgnoreCase))
    $res = [ordered]@{
      ok = $true
      enabled = ($hasCurrent -and -not $disabledBySystem)
      disabledBySystem = $disabledBySystem
      command = $currentCmd
      matchesExpected = $matchesExpected
      hasLegacy = $hasLegacy
      error = ''
    }
    Write-Output ($res | ConvertTo-Json -Compress)
    exit 0
  }

  if ($action -eq 'set') {
    $legacyRes = Remove-MatchingLegacy $runKey $approvedKey
    $legacyCleaned = ($legacyRes.cleaned.Count -gt 0)

    if ($enable) {
      $runKey.SetValue($valueName, $expectedCmd, [Microsoft.Win32.RegistryValueKind]::String)
      if ($null -ne $approvedKey) {
        $approvedKey.DeleteValue($valueName, $false)
      }
      $readBack = [string]($runKey.GetValue($valueName, ''))
      $verified = [string]::Equals($readBack.Trim(), $expectedCmd, [StringComparison]::OrdinalIgnoreCase)
      $res = [ordered]@{
        ok = $verified
        enabled = $verified
        disabledBySystem = $false
        command = $readBack.Trim()
        verified = $verified
        legacyCleaned = $legacyCleaned
        error = if ($verified) { '' } else { '注册表回读校验失败' }
      }
    } else {
      $runKey.DeleteValue($valueName, $false)
      if ($null -ne $approvedKey) {
        $approvedKey.DeleteValue($valueName, $false)
      }
      $readBack = $runKey.GetValue($valueName, $null)
      $verified = ($null -eq $readBack -or [string]::IsNullOrWhiteSpace([string]$readBack))
      $res = [ordered]@{
        ok = $verified
        enabled = (-not $verified)
        disabledBySystem = $false
        command = ''
        verified = $verified
        legacyCleaned = $legacyCleaned
        error = if ($verified) { '' } else { '移除开机自启注册表项失败' }
      }
    }
    Write-Output ($res | ConvertTo-Json -Compress)
    exit 0
  }

  if ($action -eq 'reconcile') {
    $migrated = $false
    $repaired = $false
    $legacyRes = Remove-MatchingLegacy $runKey $approvedKey
    $hadLegacy = ($legacyRes.cleaned.Count -gt 0)
    $legacyDisabled = [bool]$legacyRes.anyDisabled

    if ($hadLegacy) {
      $migrated = $true
      if (-not $legacyDisabled -and $configFlag -ne 'false') {
        $runKey.SetValue($valueName, $expectedCmd, [Microsoft.Win32.RegistryValueKind]::String)
        if ($null -ne $approvedKey) {
          $approvedKey.DeleteValue($valueName, $false)
        }
        $currentCmd = [string]($runKey.GetValue($valueName, ''))
        $hasCurrent = -not [string]::IsNullOrWhiteSpace($currentCmd)
        $disabledBySystem = $false
      } elseif (-not $hasCurrent) {
        $disabledBySystem = $legacyDisabled
      }
    }

    if ($hasCurrent) {
      if ($disabledBySystem) {
        $res = [ordered]@{
          ok = $true
          enabled = $false
          disabledBySystem = $true
          command = $currentCmd
          migrated = $migrated
          repaired = $repaired
          error = ''
        }
      } else {
        if (-not [string]::Equals($currentCmd.Trim(), $expectedCmd, [StringComparison]::OrdinalIgnoreCase)) {
          $runKey.SetValue($valueName, $expectedCmd, [Microsoft.Win32.RegistryValueKind]::String)
          $currentCmd = [string]($runKey.GetValue($valueName, ''))
          $repaired = $true
        }
        $res = [ordered]@{
          ok = $true
          enabled = $true
          disabledBySystem = $false
          command = $currentCmd.Trim()
          migrated = $migrated
          repaired = $repaired
          error = ''
        }
      }
    } elseif ($configFlag -eq 'true' -and -not $disabledBySystem) {
      $runKey.SetValue($valueName, $expectedCmd, [Microsoft.Win32.RegistryValueKind]::String)
      $currentCmd = [string]($runKey.GetValue($valueName, ''))
      $repaired = $true
      $res = [ordered]@{
        ok = $true
        enabled = $true
        disabledBySystem = $false
        command = $currentCmd.Trim()
        migrated = $migrated
        repaired = $repaired
        error = ''
      }
    } else {
      $res = [ordered]@{
        ok = $true
        enabled = $false
        disabledBySystem = $disabledBySystem
        command = ''
        migrated = $migrated
        repaired = $repaired
        error = ''
      }
    }
    Write-Output ($res | ConvertTo-Json -Compress)
    exit 0
  }

  throw "Unsupported action: $action"
} catch {
  $errRes = [ordered]@{
    ok = $false
    enabled = $false
    disabledBySystem = $false
    command = ''
    error = $_.Exception.Message
  }
  Write-Output ($errRes | ConvertTo-Json -Compress)
  exit 1
} finally {
  if ($null -ne $approvedKey) { $approvedKey.Dispose() }
  if ($null -ne $runKey) { $runKey.Dispose() }
}
`;

function createAutoStartManager({ isPackaged, execPath, rootDir }) {
  const cleanExec = path.resolve(String(execPath || ''));
  const legacyExec = isPackaged ? path.join(path.dirname(cleanExec), 'WinBob.exe') : '';
  const cleanRoot = path.resolve(String(rootDir || '')).replace(/[\\/]+$/, '');
  const expectedCommand = buildExpectedCommand({ isPackaged, execPath: cleanExec, rootDir: cleanRoot });

  function runRegistryOp(action, extraEnv = {}) {
    if (process.platform !== 'win32') {
      return Promise.resolve({
        ok: false,
        enabled: false,
        disabledBySystem: false,
        command: '',
        error: '仅支持 Windows 开机自启'
      });
    }

    return new Promise((resolve) => {
      const env = {
        ...process.env,
        POPTRANS_AS_ACTION: action,
        POPTRANS_AS_ENABLE: '0',
        POPTRANS_AS_CONFIG: 'unset',
        POPTRANS_AS_CMD: expectedCommand,
        POPTRANS_AS_EXEC: cleanExec,
        POPTRANS_AS_LEGACY_EXEC: legacyExec,
        POPTRANS_AS_ROOT: cleanRoot,
        POPTRANS_AS_VALUE_NAME: VALUE_NAME,
        POPTRANS_AS_RUN_KEY: RUN_SUBKEY,
        POPTRANS_AS_APPROVED_KEY: APPROVED_SUBKEY,
        POPTRANS_AS_LEGACY: LEGACY_VALUE_NAMES.join('|'),
        ...extraEnv
      };

      execFile(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-Command', PS_SCRIPT],
        { encoding: 'utf8', windowsHide: true, timeout: 8000, env },
        (err, stdout, stderr) => {
          const lines = String(stdout || '')
            .split(/\r?\n/)
            .map((l) => l.trim())
            .filter(Boolean);
          const jsonLine = [...lines].reverse().find((l) => l.startsWith('{'));
          if (jsonLine) {
            try {
              const parsed = JSON.parse(jsonLine);
              return resolve(parsed);
            } catch {}
          }
          resolve({
            ok: false,
            enabled: false,
            disabledBySystem: false,
            command: '',
            error: (stderr || err?.message || '读取或修改开机自启注册表失败').trim()
          });
        }
      );
    });
  }

  return {
    expectedCommand,
    getStatus() {
      return runRegistryOp('status');
    },
    setEnabled(enable) {
      return runRegistryOp('set', { POPTRANS_AS_ENABLE: enable ? '1' : '0' });
    },
    reconcile(configAutoStart = 'unset') {
      const normalized =
        configAutoStart === true || configAutoStart === 'true'
          ? 'true'
          : configAutoStart === false || configAutoStart === 'false'
            ? 'false'
            : 'unset';
      return runRegistryOp('reconcile', { POPTRANS_AS_CONFIG: normalized });
    }
  };
}

module.exports = {
  buildExpectedCommand,
  createAutoStartManager,
  VALUE_NAME,
  LEGACY_VALUE_NAMES
};
