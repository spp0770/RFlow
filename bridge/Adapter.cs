// Hardware transport only. Curve decisions and UI live in Rust.
using System;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Security.Principal;
using System.Threading;
using System.Threading.Tasks;
using LibreHardwareMonitor.Hardware;
using LibreHardwareMonitor.Hardware.Motherboard;

internal interface IChannel : IDisposable
{
    void Sample(out float temp, out float rpm);
    void Set(int duty);
    void Release();
}

// LHM 0.9.6 enters software mode before assigning the requested value.
// Seed SoftwareValue to 100 so that first transition can never pulse to zero.
// Do not persist a software mode or a sensor history between sessions.
internal sealed class VolatileSettings : ISettings
{
    public bool Contains(string key) { return false; }
    public string GetValue(string key, string fallback)
    {
        return key.EndsWith("/control/value", StringComparison.Ordinal) ? "100" : fallback;
    }
    public void SetValue(string key, string value) {}
    public void Remove(string key) {}
}

internal sealed class Hardware : IChannel
{
    readonly Computer pc = new Computer(new VolatileSettings());
    IHardware cpu, chip;
    ISensor temperature, fan, pwm;
    float? original;
    bool touched;

    internal void Open(int index)
    {
        if (!new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator))
            throw new Exception("Run RFlow as administrator to read the hardware.");
        if (!LibreHardwareMonitor.PawnIo.PawnIo.IsInstalled)
            throw new Exception("PawnIO is required for hardware access.");
        if (typeof(Computer).Assembly.GetName().Version.ToString() != "0.9.6.0")
            throw new Exception("Use the pinned LibreHardwareMonitor library.");

        pc.IsCpuEnabled = true;
        pc.IsMotherboardEnabled = true;
        pc.Open();
        var board = pc.Hardware.OfType<Motherboard>().SingleOrDefault();
        if (board == null || board.Manufacturer != Manufacturer.Gigabyte ||
            (board.Model != Model.X870_AORUS_ELITE_WIFI7_ICE && board.Model != Model.X870_AORUS_ELITE_WIFI7))
            throw new Exception("Board not supported. Expected X870 AORUS ELITE WIFI7 or ICE.");

        cpu = pc.Hardware.SingleOrDefault(h => h.HardwareType == HardwareType.Cpu);
        if (cpu == null || !cpu.Name.Contains("7800X3D"))
            throw new Exception("This thermal profile requires a Ryzen 7 7800X3D.");
        chip = board.SubHardware.SingleOrDefault(h => h.HardwareType == HardwareType.SuperIO &&
                                                h.Name == "ITE IT8696E");
        if (chip == null) throw new Exception("IT8696E controller unavailable. Check PawnIO.");
        cpu.Update();
        chip.Update();
        string label = index == 0 ? "CPU Fan" : "System Fan #" + index;
        fan = chip.Sensors.SingleOrDefault(s => s.SensorType == SensorType.Fan &&
                                          s.Index == index && s.Name == label);
        pwm = chip.Sensors.SingleOrDefault(s => s.SensorType == SensorType.Control &&
                                          s.Index == index && s.Name == label);
        temperature = cpu.Sensors.SingleOrDefault(s => s.SensorType == SensorType.Temperature &&
                                                  s.Name == "Core (Tctl/Tdie)");
        if (temperature == null || pwm == null || pwm.Control == null || fan == null)
            throw new Exception("Missing CPU sensor, fan RPM or matching control.");
        if (pwm.Control.ControlMode != ControlMode.Undefined || pwm.Control.SoftwareValue != 100)
            throw new Exception("Unexpected initial control state.");
        foreach (var s in cpu.Sensors.Concat(chip.Sensors)) s.ValuesTimeWindow = TimeSpan.Zero;
    }

    public void Sample(out float temp, out float rpm)
    {
        cpu.Update();
        chip.Update();
        temp = temperature.Value ?? float.NaN;
        rpm = fan.Value ?? float.NaN;
        if (touched && !Matches(pwm.Value, pwm.Control.SoftwareValue))
            throw new Exception("Duty readback failed. Check for another fan controller.");
    }

    static bool Matches(float? a, float? b)
    {
        return (!a.HasValue && !b.HasValue) ||
            (a.HasValue && b.HasValue && Math.Abs(a.Value - b.Value) <= 1.1f);
    }

    public void Set(int duty)
    {
        if (!touched)
        {
            original = pwm.Value;
            touched = true;
        }
        pwm.Control.SetSoftware(duty);
        chip.Update();
        if (!Matches(pwm.Value, duty)) throw new Exception("Fan duty did not match the request.");
    }

    public void Release()
    {
        if (!touched) return;
        pwm.Control.SetDefault();
        chip.Update();
        if (!Matches(pwm.Value, original))
            throw new Exception("Restore unverified. Check fan speed and reboot if necessary.");
        touched = false;
    }

    public void Dispose() { pc.Close(); }
}

internal static class Adapter
{
    // One request in flight. An absent, paused or terminated UI loses its lease.
    internal static void Serve(IChannel hw, Func<string> read, Action<string> send, int timeout)
    {
        var clock = Stopwatch.StartNew();
        var unchanged = Stopwatch.StartNew();
        float lastTemp = float.NaN, lastRpm = float.NaN;
        int reads = 0;
        bool active = false;
        try
        {
            for (;;)
            {
                var request = Task.Factory.StartNew(read);
                if (!request.Wait(timeout)) throw new Exception("Controller heartbeat expired.");
                string command = request.Result;
                if (command == null || command == "STOP") break;
                if (clock.ElapsedMilliseconds > timeout) throw new Exception("Stale command.");
                clock.Restart();

                float temp, rpm;
                hw.Sample(out temp, out rpm);
                if (!(temp >= 10 && temp <= 115 && rpm >= 150 && rpm <= 10000))
                    throw new Exception("Invalid temperature or fan RPM. Check cooling.");
                // LHM may retain the last value when a hardware update fails.
                if (temp != lastTemp || rpm != lastRpm) unchanged.Restart();
                if (unchanged.ElapsedMilliseconds > 30000)
                    throw new Exception("Both sensor values have been frozen for 30 seconds.");
                lastTemp = temp;
                lastRpm = rpm;

                int duty = 0;
                if (command == "READ" && !active) { reads++; }
                else if (command.StartsWith("SET ", StringComparison.Ordinal) && reads >= 3 &&
                         int.TryParse(command.Substring(4), NumberStyles.None, CultureInfo.InvariantCulture, out duty)
                         && duty >= 40 && duty <= 100)
                {
                    if (clock.ElapsedMilliseconds > 1000) throw new Exception("Sensor read timed out.");
                    // Recheck the latest temperature at the I/O boundary.
                    int floor = temp >= 83 ? 100 : temp >= 80 ? 90 : temp >= 78 ? 75 : 40;
                    duty = active ? Math.Max(floor, duty) : 100;
                    active = true;
                    hw.Set(duty);
                }
                else throw new Exception("Invalid control request.");
                send(string.Format(CultureInfo.InvariantCulture, "S {0:F2} {1:F0} {2}", temp, rpm, duty));
            }
        }
        finally { if (active) hw.Release(); }
    }

    static int Main(string[] args)
    {
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        int index;
        if (args.Length != 1 || !int.TryParse(args[0], out index) || index < 0 || index > 3) return 2;
        try
        {
            bool owner;
            using (var guard = new Mutex(true, @"Global\RFlow.IT8696E", out owner))
            {
                if (!owner) throw new Exception("Another RFlow adapter is running.");
                using (var hw = new Hardware())
                {
                    hw.Open(index);
                    Serve(hw, Console.ReadLine, Console.WriteLine, 2200);
                }
                Console.WriteLine("DONE");
            }
            return 0;
        }
        catch (Exception ex)
        {
            Console.WriteLine("ERROR " + ex.GetBaseException().Message.Replace('\n',' ').Replace('\r',' '));
            return 1;
        }
    }
}
