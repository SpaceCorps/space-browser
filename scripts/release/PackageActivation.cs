// Minimal Windows SDK COM interface: IApplicationActivationManager::ActivateApplication.
// Called by the clean-environment activation broker in the disposable verification lane.
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
namespace SpaceBrowserRelease {
  [ComImport, Guid("2E941141-7F97-4756-BA1D-9DECDE894A3D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IApplicationActivationManager {
    [PreserveSig] int ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string appUserModelId,
      [MarshalAs(UnmanagedType.LPWStr)] string arguments, uint options, out uint processId);
  }
  public static class Activation {
    public static int StartAndWait(string aumid, string arguments, int timeoutMs) {
      if(timeoutMs<100||timeoutMs>60000) throw new ArgumentException("Activation timeout out of bounds.");
      var type=Type.GetTypeFromCLSID(new Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C"), true);
      var manager=(IApplicationActivationManager)Activator.CreateInstance(type);
      try {
        uint processId; int hr=manager.ActivateApplication(aumid,arguments,2,out processId); // AO_NOERRORUI
        Marshal.ThrowExceptionForHR(hr);
        if(processId==0) throw new InvalidOperationException("No activated process.");
        Process process;
        try { process=Process.GetProcessById((int)processId); }
        catch(ArgumentException) { return 0; } // Very fast exit: caller must still check a new real framebuffer.
        using(process) {
          if(!process.WaitForExit(timeoutMs)) throw new TimeoutException("Registered app activation did not exit.");
          return process.ExitCode;
        }
      } finally { Marshal.ReleaseComObject(manager); }
    }
  }
}
