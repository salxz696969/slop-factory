param()
$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Collections.Concurrent;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

public sealed class MeasureJob : IDisposable {
    [StructLayout(LayoutKind.Sequential)]
    struct BasicLimit {
        public long ProcessTime, JobTime;
        public uint Flags;
        public UIntPtr MinWorkingSet, MaxWorkingSet;
        public uint ActiveLimit;
        public UIntPtr Affinity;
        public uint Priority, Scheduling;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct Io {
        public ulong ReadOps, WriteOps, OtherOps, ReadBytes, WriteBytes, OtherBytes;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Limits {
        public BasicLimit Basic;
        public Io Io;
        public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Accounting {
        public long User, Kernel, PeriodUser, PeriodKernel;
        public uint Faults, Total, Active, Terminated;
        public Io Io;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Startup {
        public int Size;
        public IntPtr Reserved, Desktop, Title;
        public int X, Y, Width, Height, XChars, YChars, Fill, Flags;
        public short Show, ReservedSize;
        public IntPtr Reserved2, Input, Output, Error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo { public IntPtr Process, Thread; public int Pid, Tid; }
    [StructLayout(LayoutKind.Sequential)]
    struct Security { public int Size; public IntPtr Descriptor; public int Inherit; }
    [StructLayout(LayoutKind.Sequential)]
    struct ParentInfo {
        public IntPtr Exit, Peb, Affinity, Priority, Pid, Parent;
    }

    [DllImport("kernel32", SetLastError=true)] static extern IntPtr CreateJobObject(IntPtr attributes, string name);
    [DllImport("kernel32", SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job, int kind, ref Limits data, int size);
    [DllImport("kernel32", SetLastError=true)] static extern bool QueryInformationJobObject(IntPtr job, int kind, IntPtr data, int size, out int length);
    [DllImport("kernel32", SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32", SetLastError=true)] static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32", SetLastError=true)] static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("kernel32", SetLastError=true)] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32", SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32", SetLastError=true)] static extern bool CreatePipe(out IntPtr read, out IntPtr write, ref Security security, int size);
    [DllImport("kernel32", SetLastError=true)] static extern bool SetHandleInformation(IntPtr handle, uint mask, uint flags);
    [DllImport("kernel32", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool CreateProcess(string app, System.Text.StringBuilder command, IntPtr processSecurity, IntPtr threadSecurity, bool inherit, uint flags, IntPtr environment, string cwd, ref Startup startup, out ProcessInfo info);
    [DllImport("kernel32", SetLastError=true)] static extern bool GetProcessIoCounters(IntPtr process, out Io io);
    [DllImport("kernel32", SetLastError=true)] static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool member);
    [DllImport("ntdll")] static extern int NtQueryInformationProcess(IntPtr process, int kind, out ParentInfo info, int size, out int length);
    [DllImport("iphlpapi")] static extern uint GetExtendedTcpTable(IntPtr table, ref int size, bool order, int family, int kind, uint reserved);

    IntPtr job;
    public int Root { get; private set; }
    public ConcurrentQueue<string> Pairing = new ConcurrentQueue<string>();
    public ConcurrentQueue<string> Printed = new ConcurrentQueue<string>();

    static void Check(bool ok) { if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error()); }
    public MeasureJob(string program, string command, string cwd) {
        job = CreateJobObject(IntPtr.Zero, null);
        Check(job != IntPtr.Zero);
        IntPtr read = IntPtr.Zero, write = IntPtr.Zero, inputRead = IntPtr.Zero, inputWrite = IntPtr.Zero;
        ProcessInfo info = new ProcessInfo();
        try {
            Limits limits = new Limits();
            limits.Basic.Flags = 0x2000; // Kill on last handle close, including supervisor failure.
            Check(SetInformationJobObject(job, 9, ref limits, Marshal.SizeOf(typeof(Limits))));
            Security security = new Security { Size = Marshal.SizeOf(typeof(Security)), Inherit = 1 };
            Check(CreatePipe(out read, out write, ref security, 0));
            Check(SetHandleInformation(read, 1, 0));
            Check(CreatePipe(out inputRead, out inputWrite, ref security, 0));
            Check(SetHandleInformation(inputWrite, 1, 0));
            Startup startup = new Startup {
                Size = Marshal.SizeOf(typeof(Startup)), Flags = 0x100,
                Input = inputRead, Output = write, Error = write
            };
            Check(CreateProcess(program, new System.Text.StringBuilder(command), IntPtr.Zero, IntPtr.Zero,
                true, 0x08000004, IntPtr.Zero, cwd, ref startup, out info));
            Check(AssignProcessToJobObject(job, info.Process));
            Root = info.Pid;
            Check(ResumeThread(info.Thread) != 0xffffffff);
            var reader = new StreamReader(new FileStream(new SafeFileHandle(read, true), FileAccess.Read));
            read = IntPtr.Zero;
            Task.Factory.StartNew(() => {
                using (reader) {
                    string line;
                    while ((line = reader.ReadLine()) != null) {
                        int at = line.IndexOf("pairingUrl:", StringComparison.OrdinalIgnoreCase);
                        if (at >= 0) { Pairing.Enqueue(line.Substring(at + 11).Trim()); continue; }
                        string old;
                        Printed.Enqueue(line);
                        if (Printed.Count > 25) Printed.TryDequeue(out old);
                    }
                }
            }, TaskCreationOptions.LongRunning);
        } catch {
            if (info.Process != IntPtr.Zero) TerminateProcess(info.Process, 1);
            Dispose();
            throw;
        } finally {
            foreach (IntPtr handle in new [] { read, write, inputRead, inputWrite, info.Process, info.Thread })
                if (handle != IntPtr.Zero) CloseHandle(handle);
        }
    }

    public class Row {
        public int pid, parent;
        public long started, privateBytes, workingSet;
        public double cpuMs;
        public ulong writeBytes;
    }
    public class Snapshot {
        public int root;
        public uint active, total;
        public double cpuMs;
        public ulong writeBytes;
        public List<Row> rows = new List<Row>();
    }
    public static int Listener(int port) {
        int size = 0;
        GetExtendedTcpTable(IntPtr.Zero, ref size, false, 2, 3, 0);
        IntPtr buffer = Marshal.AllocHGlobal(size);
        try {
            if (GetExtendedTcpTable(buffer, ref size, false, 2, 3, 0) != 0) throw new InvalidOperationException("Cannot read TCP listeners");
            int count = Marshal.ReadInt32(buffer);
            for (int i = 0; i < count; i++) {
                int row = 4 + i * 24;
                int networkPort = Marshal.ReadInt32(buffer, row + 8);
                int address = Marshal.ReadInt32(buffer, row + 4);
                if (address == 0x0100007f && ((networkPort & 255) * 256 + ((networkPort >> 8) & 255)) == port)
                    return Marshal.ReadInt32(buffer, row + 20);
            }
            return 0;
        } finally { Marshal.FreeHGlobal(buffer); }
    }
    public Snapshot Sample() {
        var result = new Snapshot { root = Root };
        int size = 8 + IntPtr.Size * 4096, length;
        IntPtr buffer = Marshal.AllocHGlobal(size);
        try {
            // Windows refuses this query unless the size is exactly that of the record.
            Check(QueryInformationJobObject(job, 8, buffer, Marshal.SizeOf(typeof(Accounting)), out length));
            var accounts = (Accounting)Marshal.PtrToStructure(buffer, typeof(Accounting));
            result.active = accounts.Active;
            result.total = accounts.Total;
            result.cpuMs = (accounts.User + accounts.Kernel) / 10000.0;
            result.writeBytes = accounts.Io.WriteBytes;
            Check(QueryInformationJobObject(job, 3, buffer, size, out length));
            int count = Marshal.ReadInt32(buffer, 4);
            for (int i = 0; i < count; i++) {
                int pid = (int)Marshal.ReadIntPtr(buffer, 8 + i * IntPtr.Size).ToInt64();
                try {
                    using (var process = Process.GetProcessById(pid)) {
                        ParentInfo parent;
                        Io io;
                        bool member;
                        if (!IsProcessInJob(process.Handle, job, out member) || !member ||
                            NtQueryInformationProcess(process.Handle, 0, out parent,
                            Marshal.SizeOf(typeof(ParentInfo)), out length) != 0 ||
                            !GetProcessIoCounters(process.Handle, out io)) continue;
                        result.rows.Add(new Row {
                            pid = pid, parent = (int)parent.Parent.ToInt64(), started = process.StartTime.ToUniversalTime().Ticks,
                            privateBytes = process.PrivateMemorySize64, workingSet = process.WorkingSet64,
                            cpuMs = process.TotalProcessorTime.TotalMilliseconds, writeBytes = io.WriteBytes
                        });
                    }
                } catch (ArgumentException) {} catch (InvalidOperationException) {} catch (Win32Exception) {}
            }
        } finally { Marshal.FreeHGlobal(buffer); }
        return result;
    }
    public void Dispose() {
        if (job == IntPtr.Zero) return;
        TerminateJobObject(job, 1);
        var deadline = DateTime.UtcNow.AddSeconds(5);
        try {
            while (Sample().active != 0 && DateTime.UtcNow < deadline)
                System.Threading.Thread.Sleep(50);
        } catch (Win32Exception) {} finally {
            CloseHandle(job);
            job = IntPtr.Zero;
        }
    }
}
"@
$jobs = @{}
try {
    [Console]::WriteLine('{"ready":true}')
    while ($null -ne ($line = [Console]::ReadLine())) {
        $request = ConvertFrom-Json $line
        try {
            switch ($request.op) {
                'start' {
                    if ($jobs.ContainsKey($request.key)) { throw 'Duplicate job key' }
                    $previous = @{}
                    try {
                        foreach ($property in $request.env.PSObject.Properties) {
                            $previous[$property.Name] = [Environment]::GetEnvironmentVariable($property.Name)
                            [Environment]::SetEnvironmentVariable($property.Name, [string]$property.Value)
                        }
                        $job = [MeasureJob]::new($request.program, $request.command, $request.cwd)
                    } finally {
                        foreach ($name in $previous.Keys) {
                            [Environment]::SetEnvironmentVariable($name, $previous[$name])
                        }
                    }
                    $jobs.Add($request.key, $job)
                    $result = @{ pid = $job.Root }
                }
                'sample' {
                    $snapshots = @()
                    $pairing = @{}
                    foreach ($key in $jobs.Keys) {
                        $job = $jobs[$key]
                        $snapshots += @{ key = $key; snapshot = $job.Sample() }
                        $url = $null
                        while ($job.Pairing.TryDequeue([ref]$url)) { $pairing[$key] = $url }
                    }
                    $process = Get-Process -Id $PID
                    $result = @{ jobs = $snapshots; pairing = $pairing; helper = @{
                        privateBytes = $process.PrivateMemorySize64
                        workingSet = $process.WorkingSet64
                        cpuMs = $process.TotalProcessorTime.TotalMilliseconds
                    } }
                }
                'printed' {
                    $result = @{ lines = @($jobs[$request.key].Printed.ToArray()) }
                }
                'listener' {
                    $pidFound = [MeasureJob]::Listener([int]$request.port)
                    $owner = $null
                    foreach ($key in $jobs.Keys) {
                        if ($pidFound -ne 0 -and ($jobs[$key].Sample().rows.pid -contains $pidFound)) { $owner = $key; break }
                    }
                    $result = @{ pid = $pidFound; owner = $owner }
                }
                'stop' {
                    foreach ($job in $jobs.Values) { $job.Dispose() }
                    $jobs.Clear()
                    $result = @{ stopped = $true }
                }
                default { throw 'Unknown operation' }
            }
            [Console]::WriteLine((ConvertTo-Json -Compress -Depth 8 @{ id = $request.id; result = $result }))
        } catch {
            [Console]::WriteLine((ConvertTo-Json -Compress @{ id = $request.id; error = $_.Exception.Message }))
        }
    }
} finally {
    foreach ($job in $jobs.Values) { $job.Dispose() }
}
