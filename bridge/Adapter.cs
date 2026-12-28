// Hardware transport only. Curve decisions and UI live in Rust.
using System;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Security.Principal;
using System.Threading;
using System.Threading.Tasks;
using LibreHardwareMonitor.Hardware;
using System.Collections.Generic;
using System.Text.RegularExpressions;

internal interface IChannel : IDisposable
{
    bool Writable { get; }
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

internal static class Policy
{
    internal static bool CpuLabel(string name)
    {
        switch (name)
        {
            case "CPU Package": case "Core Max": case "CPU Cores":
            case "Core (Tctl/Tdie)": case "Core (Tctl)": case "Core (Tdie)": return true;
            default: return false;
        }
    }

    // Match both labels as well as the controller and index. No pump, OPT, VRM or GPU outputs.
    internal static bool Paired(string rpm, string pwm)
    {
        string fan = Regex.Replace(rpm.ToUpperInvariant(), @"[ _#-]", "");
        string control = Regex.Replace(pwm.ToUpperInvariant(), @"[ _#-]", "");
        return Regex.IsMatch(fan, @"^(?:(?:CPU|SYSTEM|SYS|CHASSIS|CHA|CASE)(?:FAN)?[0-9]*|FAN[0-9]+)$")
            && (control == fan || control == fan + "CONTROL");
    }

    internal static string Clean(string value)
    {
        return value.Replace('\t',' ').Replace('\r',' ').Replace('\n',' ').Trim();
    }
}

internal sealed class Hardware : IChannel
{
    readonly Computer pc = new Computer(new VolatileSettings());
    IHardware chip;
    ISensor fan, pwm;
    ISensor[] temperatures;
    IHardware[] sources;
    float? original;
    bool touched;
    public bool Writable { get {return pwm != null;} }

    sealed class Channel
    {
        public ISensor Fan, Control;
        public string Name, Reason;
        public int Speed;
    }

    static Channel Describe(IHardware device, ISensor speed)
    {
        var item = new Channel {
            Fan=speed,
            Name=Policy.Clean(device.Name + " / " + speed.Name + " [" + speed.Index + "]"),
            Speed=(int)Math.Round(speed.Value ?? 0),
            Reason="Monitoring only. No unambiguous motherboard PWM pair."
        };
        if (device.HardwareType != HardwareType.SuperIO) return item;
        var controls = device.Sensors.Where(s => s.SensorType == SensorType.Control &&
                                                s.Index == speed.Index).ToArray();
        if (controls.Length != 1 || device.Sensors.Count(s => s.SensorType == SensorType.Fan &&
            s.Index == speed.Index) != 1) return item;
        var control = controls[0];
        var io = control.Control;
        if (!Policy.Paired(speed.Name,control.Name) || io == null ||
            io.ControlMode != ControlMode.Undefined || io.SoftwareValue != 100 ||
            !(io.MinSoftwareValue <= 40 && io.MaxSoftwareValue >= 100)) return item;
        if (!(speed.Value >= 150 && speed.Value <= 10000))
        {
            item.Reason="Monitoring only. Check RPM and rescan with the fan spinning.";
            return item;
        }
        item.Control=control;
        item.Reason="-";
        return item;
    }

    static bool IsGpu(IHardware device)
    {
        return device.HardwareType == HardwareType.GpuNvidia ||
               device.HardwareType == HardwareType.GpuAmd ||
               device.HardwareType == HardwareType.GpuIntel;
    }

    static string Labels(ISensor[] sensors)
    {
        return Policy.Clean(string.Join(" + ", sensors.Select(s => s.Hardware.Name).Distinct()));
    }

    internal bool Open()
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
        // An unavailable graphics driver should not block CPU-only monitoring.
        try { pc.IsGpuEnabled = true; } catch (Exception) { pc.IsGpuEnabled = false; }
        var devices = pc.Hardware.Concat(pc.Hardware.SelectMany(h => h.SubHardware)).Distinct();
        var sensors = new List<ISensor>();
        var fans = new List<Channel>();
        foreach (var device in devices)
        {
            try { device.Update(); } catch (Exception) { continue; }
            foreach (var s in device.Sensors)
            {
                s.ValuesTimeWindow=TimeSpan.Zero;
                if (s.SensorType==SensorType.Temperature && s.Value>=10 && s.Value<=115)
                    sensors.Add(s);
                if (s.SensorType==SensorType.Fan && s.Value>=0 && s.Value<=30000)
                    fans.Add(Describe(device,s));
            }
        }
        var cpu = sensors.Where(s => s.Hardware.HardwareType==HardwareType.Cpu &&
            Policy.CpuLabel(s.Name)).ToArray();
        if (cpu.Length==0) throw new Exception("No supported CPU package sensor. Check PawnIO and sensor access.");
        var gpu = sensors.Where(s => IsGpu(s.Hardware) && s.Name=="GPU Core").ToArray();
        Console.WriteLine("T\t{0}\t{1}",Labels(cpu),gpu.Length==0 ? "-" : Labels(gpu));
        if (fans.Count==0)
            fans.Add(new Channel {Name="Temperatures only",Reason="No fan tachometers exposed. Monitoring temperatures only."});
        for (int i=0;i<fans.Count;i++)
        {
            var f=fans[i];
            Console.WriteLine("F\t{0}\t{1}\t{2}\t{3}",i,f.Name,f.Speed,f.Reason);
        }
        Console.WriteLine("READY");
        var selection=Task.Factory.StartNew<string>(Console.ReadLine);
        if (!selection.Wait(120000) || selection.Result==null) return false;
        var args=selection.Result.Split(' ');
        int id;
        if (args.Length!=3 || args[0]!="OPEN" || !int.TryParse(args[1],out id) || id<0 ||
            id>=fans.Count || !(args[2]=="0" || (args[2]=="1" && gpu.Length>0)))
            throw new Exception("Invalid fan or sensor selection.");
        fan=fans[id].Fan;
        pwm=fans[id].Control;
        chip=fan==null ? null : fan.Hardware;
        temperatures=args[2]=="1" ? cpu.Concat(gpu).ToArray() : cpu;
        sources=temperatures.Select(s=>s.Hardware).Concat(new[]{chip}).Where(h=>h!=null).Distinct().ToArray();
        return true;
    }

    public void Sample(out float temp, out float rpm)
    {
        foreach (var device in sources) device.Update();
        temp=0;
        foreach (var s in temperatures)
        {
            if (!(s.Value>=10 && s.Value<=115)) throw new Exception("A selected temperature sensor dropped out.");
            temp=Math.Max(temp,s.Value.Value);
        }
        rpm=fan==null ? 0 : (fan.Value ?? float.NaN);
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
        if (!Writable) throw new Exception("Read-only channel.");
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
                if (!(temp >= 10 && temp <= 115 && rpm >= 0 && rpm <= 30000))
                    throw new Exception("Invalid temperature or fan RPM. Check cooling.");
                // LHM may retain the last value when a hardware update fails.
                if (temp != lastTemp || rpm != lastRpm) unchanged.Restart();
                if (active && unchanged.ElapsedMilliseconds > 30000)
                    throw new Exception("Both sensor values have been frozen for 30 seconds.");
                lastTemp = temp;
                lastRpm = rpm;

                int duty = 0;
                bool spinning = rpm >= 150 && rpm <= 10000;
                if (command == "READ" && !active) { reads = spinning ? reads + 1 : 0; }
                else if (command.StartsWith("SET ", StringComparison.Ordinal) && hw.Writable && spinning && reads >= 3 &&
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
        Console.OutputEncoding = new System.Text.UTF8Encoding(false);
        if (args.Length != 1 || args[0] != "--discover") return 2;
        try
        {
            bool owner;
            using (var guard = new Mutex(true, @"Global\RFlow.IT8696E", out owner))
            {
                if (!owner) throw new Exception("Another RFlow adapter is running.");
                using (var hw = new Hardware())
                {
                    if (!hw.Open()) return 0;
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
