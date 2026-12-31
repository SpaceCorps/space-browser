// Minimal Windows SDK COM interface: IApplicationActivationManager::ActivateApplication.
// Calls are made only from the disposable installed-package verification lane.
using System;
using System.Runtime.InteropServices;
namespace SpaceBrowserRelease {
  [ComImport, Guid("2E941141-7F97-4756-BA1D-9DECDE894A3D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IApplicationActivationManager {
    [PreserveSig] int ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string appUserModelId,
      [MarshalAs(UnmanagedType.LPWStr)] string arguments, uint options, out uint processId);
  }
  public static class Activation {
    public static uint Start(string aumid, string arguments) {
      var type=Type.GetTypeFromCLSID(new Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C"), true);
      var manager=(IApplicationActivationManager)Activator.CreateInstance(type);
      try {
        uint processId; int hr=manager.ActivateApplication(aumid,arguments,2,out processId); // AO_NOERRORUI
        Marshal.ThrowExceptionForHR(hr);
        if(processId==0) throw new InvalidOperationException("No activated process.");
        return processId;
      } finally { Marshal.ReleaseComObject(manager); }
    }
  }
}
