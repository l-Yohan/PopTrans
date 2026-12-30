using System;
using System.Diagnostics;
using System.IO;
using System.Text;

static class LegacyWinBobLauncher
{
    static string QuoteArg(string arg)
    {
        if (string.IsNullOrEmpty(arg)) return "\"\"";
        bool needsQuote = false;
        foreach (char c in arg)
        {
            if (c == ' ' || c == '\t' || c == '"')
            {
                needsQuote = true;
                break;
            }
        }
        if (!needsQuote) return arg;

        var sb = new StringBuilder();
        sb.Append('"');
        int backslashes = 0;
        foreach (char c in arg)
        {
            if (c == '\\')
            {
                backslashes++;
            }
            else if (c == '"')
            {
                sb.Append('\\', backslashes * 2 + 1);
                sb.Append('"');
                backslashes = 0;
            }
            else
            {
                if (backslashes > 0)
                {
                    sb.Append('\\', backslashes);
                    backslashes = 0;
                }
                sb.Append(c);
            }
        }
        if (backslashes > 0) sb.Append('\\', backslashes * 2);
        sb.Append('"');
        return sb.ToString();
    }

    [STAThread]
    static int Main(string[] args)
    {
        string baseDir = AppDomain.CurrentDomain.BaseDirectory;
        string targetExe = Path.Combine(baseDir, "PopTrans.exe");
        if (!File.Exists(targetExe)) return 1;

        bool waitForExit = false;
        var argBuilder = new StringBuilder();
        if (args != null)
        {
            for (int i = 0; i < args.Length; i++)
            {
                string a = args[i] ?? "";
                if (string.Equals(a, "--self-test", StringComparison.OrdinalIgnoreCase))
                {
                    waitForExit = true;
                }
                if (i > 0) argBuilder.Append(' ');
                argBuilder.Append(QuoteArg(a));
            }
        }

        try
        {
            var psi = new ProcessStartInfo
            {
                FileName = targetExe,
                Arguments = argBuilder.ToString(),
                WorkingDirectory = baseDir,
                UseShellExecute = false
            };
            var proc = Process.Start(psi);
            if (waitForExit && proc != null)
            {
                proc.WaitForExit();
                return proc.ExitCode;
            }
            return 0;
        }
        catch
        {
            return 1;
        }
    }
}
