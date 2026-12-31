# Collects PC facts for coredir-bench. Prints one JSON line.
$ErrorActionPreference = 'Stop'
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$cs = Get-CimInstance Win32_ComputerSystem
$os = Get-CimInstance Win32_OperatingSystem
$cv = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$disks = @(Get-CimInstance Win32_DiskDrive | Sort-Object Size -Descending | ForEach-Object { $_.Model.Trim() } | Select-Object -Unique)
$explorer = ''
try { $explorer = (Get-Item "$env:WINDIR\explorer.exe").VersionInfo.ProductVersion } catch {}
$psver = $PSVersionTable.PSVersion.ToString()
[pscustomobject]@{
    cpu              = $cpu.Name.Trim()
    cores            = [int]$cpu.NumberOfCores
    logical          = [int]$cpu.NumberOfLogicalProcessors
    ram_gb           = [math]::Round($cs.TotalPhysicalMemory / 1GB, 1)
    os_name          = $os.Caption.Trim()
    os_build         = "$($cv.CurrentBuild).$($cv.UBR) $($cv.DisplayVersion)"
    disks            = $disks
    explorer_version = $explorer
    locale           = (Get-Culture).Name
    powershell       = $psver
} | ConvertTo-Json -Compress
