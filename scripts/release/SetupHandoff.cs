using System;
using System.IO;
using System.Security.Cryptography;
using System.Text;
public static class SetupHandoff {
    const int MaxFile = 8*1024*1024, MaxEnvelope = 16*1024*1024+4096;
    static readonly byte[] Magic=Encoding.ASCII.GetBytes("SBH1");
    static void Check(bool ok){if(!ok)throw new InvalidDataException("Encrypted release handoff refused.");}
    static byte[] Read(string path,int bound){var f=new FileInfo(path);Check(f.Exists && f.Length>0 && f.Length<=bound && (f.Attributes & FileAttributes.ReparsePoint)==0);return File.ReadAllBytes(path);}
    static void NewFile(string path,byte[] data){using(var f=new FileStream(path,FileMode.CreateNew,FileAccess.Write,FileShare.None)){f.Write(data,0,data.Length);}}
    static byte[] AAD(string context,byte[] pub){
        Check(context.Length>0 && context.Length<2048 && pub.Length<2048);
        return Encoding.UTF8.GetBytes(context+"\nkey_sha256="+Convert.ToHexString(SHA256.HashData(pub)).ToLowerInvariant());
    }
    static byte[] Exact(BinaryReader r,int length){Check(length>=0 && length<=MaxEnvelope);var b=r.ReadBytes(length);Check(b.Length==length);return b;}
    public static void Generate(string privatePath,string publicPath){
        using(var rsa=RSA.Create(3072)){
            byte[] pk=rsa.ExportPkcs8PrivateKey();
            try{NewFile(privatePath,pk);NewFile(publicPath,rsa.ExportSubjectPublicKeyInfo());}
            finally{CryptographicOperations.ZeroMemory(pk);}
        }
    }
    public static void Encrypt(string publicPath,string zip,string setup,string envelope,string context){
        byte[] pub=Read(publicPath,2048), a=Read(zip,MaxFile), b=Read(setup,MaxFile), plain=null, key=RandomNumberGenerator.GetBytes(32);
        try{
            using(var m=new MemoryStream())using(var w=new BinaryWriter(m)){w.Write(a.Length);w.Write(a);w.Write(b.Length);w.Write(b);w.Flush();plain=m.ToArray();}
            byte[] nonce=RandomNumberGenerator.GetBytes(12), tag=new byte[16], cipher=new byte[plain.Length], wrapped;
            using(var rsa=RSA.Create()){rsa.ImportSubjectPublicKeyInfo(pub,out int n);Check(n==pub.Length && rsa.KeySize==3072);wrapped=rsa.Encrypt(key,RSAEncryptionPadding.OaepSHA256);}
            using(var gcm=new AesGcm(key,16)){gcm.Encrypt(nonce,plain,cipher,tag,AAD(context,pub));}
            using(var f=new FileStream(envelope,FileMode.CreateNew,FileAccess.Write,FileShare.None))using(var w=new BinaryWriter(f)){
                w.Write(Magic);w.Write(wrapped.Length);w.Write(cipher.Length);w.Write(nonce);w.Write(tag);w.Write(wrapped);w.Write(cipher);
            }
        }finally{CryptographicOperations.ZeroMemory(key);if(plain!=null)CryptographicOperations.ZeroMemory(plain);}
    }
    public static void Decrypt(string privatePath,string publicPath,string envelope,string zip,string setup,string context){
        byte[] pk=Read(privatePath,8192), pub=Read(publicPath,2048), data=Read(envelope,MaxEnvelope), key=null, plain=null;
        try{
            using(var r=new BinaryReader(new MemoryStream(data,false))){
                Check(Convert.ToHexString(Exact(r,4))==Convert.ToHexString(Magic));int wrapLen=r.ReadInt32(), len=r.ReadInt32();
                Check(wrapLen==384 && len>8 && len<=2*MaxFile+8 && r.BaseStream.Length==4+4+4+12+16+wrapLen+len);
                byte[] nonce=Exact(r,12), tag=Exact(r,16), wrapped=Exact(r,wrapLen), cipher=Exact(r,len);
                using(var rsa=RSA.Create()){
                    rsa.ImportPkcs8PrivateKey(pk,out int n);Check(n==pk.Length && rsa.KeySize==3072 && Convert.ToHexString(rsa.ExportSubjectPublicKeyInfo())==Convert.ToHexString(pub));
                    key=rsa.Decrypt(wrapped,RSAEncryptionPadding.OaepSHA256);Check(key.Length==32);
                }
                plain=new byte[len];
                using(var gcm=new AesGcm(key,16)){gcm.Decrypt(nonce,cipher,tag,plain,AAD(context,pub));}
                using(var p=new BinaryReader(new MemoryStream(plain,false))){
                    int alen=p.ReadInt32();Check(alen>0 && alen<=MaxFile);byte[] a=Exact(p,alen);
                    int blen=p.ReadInt32();Check(blen>0 && blen<=MaxFile && p.BaseStream.Length==8+alen+blen);byte[] b=Exact(p,blen);
                    Check(!File.Exists(zip) && !File.Exists(setup));NewFile(zip,a);NewFile(setup,b);
                }
            }
        }finally{CryptographicOperations.ZeroMemory(pk);if(key!=null)CryptographicOperations.ZeroMemory(key);if(plain!=null)CryptographicOperations.ZeroMemory(plain);}
    }
}
