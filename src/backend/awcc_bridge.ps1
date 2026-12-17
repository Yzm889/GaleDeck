# GaleDeck AWCC WMI bridge.
#
# Some Dell G-series ACPI WMI providers accept Thermal_Information and
# Thermal_Control invocations through System.Management but reject the same
# request from a plain application COM proxy. This tiny line protocol keeps
# one managed WMI proxy alive and forwards only validated AWCC method calls.
# Protocol (UTF-8 / ASCII): write "<MethodName> <unsigned-decimal-arg2>\n";
# read "OK <hex-uint32>\n" or "ERR <reason>\n". Startup banner: "READY".

$ErrorActionPreference = 'Stop'
try {
    [Console]::InputEncoding = [System.Text.Encoding]::UTF8
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    Add-Type -AssemblyName System.Management

    $searcher = New-Object System.Management.ManagementObjectSearcher(
        'root\wmi', 'SELECT * FROM AWCCWmiMethodFunction')
    $instances = $searcher.Get()
    $awcc = $null
    foreach ($candidate in $instances) { $awcc = $candidate; break }
    if ($null -eq $awcc) {
        [Console]::Out.WriteLine('ERR AWCCWmiMethodFunction instance not found')
        exit 3
    }
    [Console]::Out.WriteLine("READY $($awcc.Path.RelativePath)")
} catch {
    [Console]::Out.WriteLine("ERR init: $($_.Exception.Message)")
    exit 3
}

$allowed = @('Thermal_Information', 'Thermal_Control', 'GetFanSensors')
while ($true) {
    $line = [Console]::In.ReadLine()
    if ($null -eq $line) { break }
    $parts = $line.Trim().Split(' ')
    if ($parts.Length -ne 2 -or ($allowed -notcontains $parts[0])) {
        [Console]::Out.WriteLine('ERR invalid request')
        continue
    }
    try {
        [uint32]$arg = 0
        if (-not [uint32]::TryParse($parts[1],
                [System.Globalization.NumberStyles]::None,
                [System.Globalization.CultureInfo]::InvariantCulture, [ref]$arg)) {
            [Console]::Out.WriteLine('ERR invalid argument')
            continue
        }
        $in = $awcc.GetMethodParameters($parts[0])
        $in['arg2'] = $arg
        $out = $awcc.InvokeMethod($parts[0], $in, $null)
        [uint32]$value = [uint32]$out['argr']
        [Console]::Out.WriteLine(('OK {0:X8}' -f $value))
    } catch {
        [Console]::Out.WriteLine("ERR invoke: $($_.Exception.Message)（请以管理员身份运行，并关闭占用 AWCC 的软件）")
    }
}
