// Tests the actual IPC loop with a fake sensor and output. Never opens a device.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Threading;

internal sealed class FakeFan : IChannel
{
    internal int Restores, Samples;
    internal List<int> Writes = new List<int>();
    internal float Temp = 55, Rpm = 900;
    internal bool FailWrite;
    public void Sample(out float temp, out float rpm)
    {
        Samples++;
        temp = Temp;
        rpm = Rpm;
    }
    public void Set(int duty)
    {
        Writes.Add(duty);
        if (FailWrite) throw new Exception("Test write failure");
    }
    public void Release() { Restores++; }
    public void Dispose() {}
}

internal static class Tests
{
    static void Check(bool ok, string error)
    {
        if (!ok) throw new Exception(error);
    }

    static void Case(string name, string commands, string expected, int releases, bool failure)
    {
        var hw = new FakeFan();
        var queue = new Queue<string>(commands.Split(' '));
        bool failed = false;
        try
        {
            Adapter.Serve(hw, delegate {
                if (queue.Count == 0) return null;
                string cmd = queue.Dequeue();
                if (cmd == "WAIT") { Thread.Sleep(1500); return null; }
                if (cmd == "HOT") { hw.Temp = 84; return "SET 42"; }
                if (cmd == "WARM") { hw.Temp = 78; return "SET 42"; }
                if (cmd == "STALL") { hw.Rpm = 0; return "SET 42"; }
                if (cmd == "NAN") { hw.Temp = float.NaN; return "SET 42"; }
                if (cmd == "FAIL") { hw.FailWrite = true; return "SET 42"; }
                return cmd.Replace('_',' ');
            }, delegate(string response) {
                Check(response.StartsWith("S "), "Unexpected response");
            }, 500);
        }
        catch (Exception ex) { failed = true; Console.WriteLine("  " + ex.Message); }
        Check(failed == failure && hw.Restores == releases &&
              string.Join(",", hw.Writes) == expected, "Failed " + name);
        Console.WriteLine("PASS " + name);
    }

    static void Main(string[] args)
    {
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        // Test-only pipe endpoint for the Rust integration test.
        if (args.Length != 0)
        {
            var fan = new FakeFan();
            Adapter.Serve(fan, Console.ReadLine, Console.WriteLine, 2200);
            Check(fan.Restores == 1, "Restore missing");
            Console.WriteLine("DONE");
            return;
        }
        const string ready = "READ READ READ ";
        const string on = ready + "SET_62 ";
        Case("read-only", ready + "STOP", "", 0, false);
        Case("premature write", "READ SET_50", "", 0, true);
        Case("duty floor", ready + "SET_39", "", 0, true);
        Case("duty ceiling", ready + "SET_101", "", 0, true);
        Case("handoff and stop", on + "SET_50 STOP", "100,50", 1, false);
        Case("guard", on + "WARM HOT STOP", "100,75,100", 1, false);
        Case("stall", on + "STALL", "100", 1, true);
        Case("missing temperature", on + "NAN", "100", 1, true);
        Case("failed write", ready + "FAIL", "100", 1, true);
        Case("EOF", ready + "SET_62", "100", 1, false);
        Case("bad command", on + "UNKNOWN", "100", 1, true);
        Case("timeout", on + "WAIT", "100", 1, true);
    }
}
