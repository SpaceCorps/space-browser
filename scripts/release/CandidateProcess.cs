// A verified candidate never inherits the signing/operator/runner environment.
// This is an environment boundary, NOT an operating-system sandbox.
using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading.Tasks;
namespace SpaceBrowserRelease {
  public sealed class CandidateResult {
    public int ExitCode { get; set; }
    public string Output { get; set; }
    public bool Overflow { get; set; }
  }
  public static class CandidateProcess {
    const int CaptureLimit=32768;
    static async Task<Tuple<string,bool>> Drain(StreamReader stream) {
      var sb=new StringBuilder(); var buf=new char[4096]; bool overflow=false;
      int n; while((n=await stream.ReadAsync(buf,0,buf.Length).ConfigureAwait(false))!=0) {
        int remaining=CaptureLimit-sb.Length; if(n>remaining) overflow=true;
        if(remaining>0) sb.Append(buf,0,Math.Min(remaining,n));
      }
      return Tuple.Create(sb.ToString(),overflow);
    }
    public static CandidateResult Run(string executable,string[] arguments,string windows,string temp,int timeoutMs) {
      if(!Path.IsPathFullyQualified(executable)||!File.Exists(executable)||!Path.IsPathFullyQualified(windows)||!Directory.Exists(windows)||!Path.IsPathFullyQualified(temp)||!Directory.Exists(temp)||timeoutMs<100||timeoutMs>120000) throw new ArgumentException("Invalid candidate launch input.");
      var start=new ProcessStartInfo {FileName=executable,WorkingDirectory=temp,UseShellExecute=false,CreateNoWindow=true,RedirectStandardOutput=true,RedirectStandardError=true};
      // Do not copy PATH, HOME, GitHub/Azure tokens, OIDC/runtime credentials, tool configs, or user profile.
      start.Environment.Clear(); start.Environment["SystemRoot"]=windows; start.Environment["WINDIR"]=windows; start.Environment["TEMP"]=temp; start.Environment["TMP"]=temp;
      foreach(var arg in arguments) start.ArgumentList.Add(arg);
      using(var process=Process.Start(start)) {
        if(process==null) throw new InvalidOperationException("Candidate launch failed.");
        var stdout=Drain(process.StandardOutput); var stderr=Drain(process.StandardError);
        if(!process.WaitForExit(timeoutMs)) {
          try {process.Kill(true);} catch(InvalidOperationException){}
          process.WaitForExit(5000); throw new TimeoutException("Candidate launch timed out.");
        }
        if(!Task.WaitAll(new Task[]{stdout,stderr},5000)) throw new TimeoutException("Candidate output exceeded process lifetime.");
        return new CandidateResult {ExitCode=process.ExitCode,Output=stdout.Result.Item1,Overflow=stdout.Result.Item2||stderr.Result.Item2};
      }
    }
  }
}
