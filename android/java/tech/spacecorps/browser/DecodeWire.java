package tech.spacecorps.browser;

import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructPollfd;
import java.io.FileDescriptor;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/** Fixed-size protocol; no Java object graph of document-controlled content. */
final class DecodeWire {
    static final int REQUEST = 1, MAGIC = 0x53425231, HEADER = 96;
    static final int MAX_INPUT = 256 * 1024, MAX_DIMENSION = 512, MAX_RGBA = 512 * 512 * 4;
    static final int MAX_SOURCE_DIMENSION=1280, MAX_SOURCE_PIXELS=1_000_000;
    static final int MAX_OUTPUT = 16 + MAX_RGBA;
    static final int INTERNET_DENIED = 1, PRIVATE_CANARY_DENIED = 2, INET_SOCKET_DENIED = 4, OS_ISOLATED = 8;
    static final int CANARY_NOT_VISIBLE = 16, CANARY_OPENED = 32, CANARY_OTHER = 64;
    static final int CANARY_MASK = PRIVATE_CANARY_DENIED | CANARY_NOT_VISIBLE | CANARY_OPENED | CANARY_OTHER;
    static final int OK = 0, REJECTED = 1;
    static final long DEADLINE_MS = 6000;
    static final String CANARY = "space-browser-isolated-decoder-fixture-canary";
    private DecodeWire() {}

    static void close(ParcelFileDescriptor fd) {
        if (fd != null) try { fd.close(); } catch (IOException ignored) {}
    }
    static void nonblocking(ParcelFileDescriptor fd) throws IOException {
        try {
            FileDescriptor raw = fd.getFileDescriptor();
            Os.fcntlInt(raw, OsConstants.F_SETFL, Os.fcntlInt(raw, OsConstants.F_GETFL, 0) | OsConstants.O_NONBLOCK);
        } catch (ErrnoException e) { throw new IOException("Pipe flags"); }
    }
    static void waitReady(FileDescriptor fd, short events, long deadline) throws IOException {
        for (;;) {
            long remaining = deadline - SystemClock.elapsedRealtime();
            if (remaining <= 0 || Thread.currentThread().isInterrupted()) throw new IOException("Decoder deadline/cancel");
            StructPollfd p = new StructPollfd(); p.fd=fd; p.events=events;
            try {
                int n=Os.poll(new StructPollfd[]{p}, (int)Math.min(remaining, 100));
                if (n>0) return; // caller handles EOF, EPIPE, and EAGAIN
            } catch (ErrnoException e) { if(e.errno!=OsConstants.EINTR)throw new IOException("Decoder pipe poll"); }
        }
    }
    static void write(ParcelFileDescriptor fd, byte[] bytes, long deadline) throws IOException {
        FileDescriptor raw = fd.getFileDescriptor();
        for (int at=0; at<bytes.length;) {
            waitReady(raw, (short)OsConstants.POLLOUT, deadline);
            try {
                int n = Os.write(raw, bytes, at, Math.min(8192, bytes.length-at));
                if(n<=0)throw new IOException("Decoder pipe closed");
                at+=n;
            } catch(ErrnoException e) {
                if(e.errno!=OsConstants.EINTR&&e.errno!=OsConstants.EAGAIN)throw new IOException("Decoder pipe write");
            }
        }
    }
    static byte[] read(ParcelFileDescriptor fd, int count, int max, long deadline) throws IOException {
        if(count<0||count>max)throw new IOException("Decoder frame size");
        byte[] bytes=new byte[count];FileDescriptor raw=fd.getFileDescriptor();
        for(int at=0;at<count;){
            waitReady(raw,(short)OsConstants.POLLIN,deadline);
            try {
                int n=Os.read(raw,bytes,at,Math.min(8192,count-at));
                if(n<=0)throw new IOException("Decoder pipe truncated");
                at+=n;
            } catch(ErrnoException e) {
                if(e.errno!=OsConstants.EINTR&&e.errno!=OsConstants.EAGAIN)throw new IOException("Decoder pipe read");
            }
        }
        return bytes;
    }
    static void eof(ParcelFileDescriptor fd,long deadline) throws IOException{
        FileDescriptor raw=fd.getFileDescriptor();byte[] b=new byte[1];
        for(;;){
            waitReady(raw,(short)OsConstants.POLLIN,deadline);
            try{if(Os.read(raw,b,0,1)==0)return;throw new IOException("Decoder trailing bytes");}
            catch(ErrnoException e){if(e.errno!=OsConstants.EINTR&&e.errno!=OsConstants.EAGAIN)throw new IOException("Decoder pipe close");}
        }
    }
    static File fixedCanary(String dataDir)throws IOException{
        if(dataDir==null||!new File(dataDir).isAbsolute())throw new IOException("Missing system app data path");
        for(String part:dataDir.split("/"))if(part.equals("..")||part.equals("."))throw new IOException("Invalid system app data path");
        return new File(new File(dataDir,"files"),CANARY);
    }
    static byte[] canaryPathDigest(File fixed)throws IOException{
        try{return MessageDigest.getInstance("SHA-256").digest(fixed.getAbsolutePath().getBytes(StandardCharsets.UTF_8));}
        catch(NoSuchAlgorithmException e){throw new IOException("Missing SHA-256");}
    }
    static boolean fixtureDenied(byte[] expected,byte[] observed,int flags){
        int category=flags&CANARY_MASK;
        return expected!=null&&observed!=null&&expected.length==32&&observed.length==32&&
            MessageDigest.isEqual(expected,observed)&&(category==PRIVATE_CANARY_DENIED||category==CANARY_NOT_VISIBLE);
    }
    static byte[] header(long token,long generation,int uid,int flags,int status,int length,byte[] canaryPathDigest,long rssBefore,long rssAfter,long decodeNs) {
        if(canaryPathDigest.length!=32)throw new IllegalArgumentException("Invalid path digest length");
        return ByteBuffer.allocate(HEADER).order(ByteOrder.LITTLE_ENDIAN).putInt(MAGIC).putInt(3)
            .putLong(token).putLong(generation).putInt(uid).putInt(flags).putInt(status).putInt(length).put(canaryPathDigest)
            .putLong(rssBefore).putLong(rssAfter).putLong(decodeNs).array();
    }
    static final class PixelFrame {
        final int sourceWidth,sourceHeight,width,height;
        final byte[] rgba;
        PixelFrame(byte[] raw) throws IOException {
            if(raw==null||raw.length<20||raw.length>MAX_OUTPUT)throw new IOException("Invalid RGBA frame");
            ByteBuffer b=ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
            sourceWidth=b.getInt();sourceHeight=b.getInt();width=b.getInt();height=b.getInt();
            if(sourceWidth<1||sourceWidth>MAX_SOURCE_DIMENSION||sourceHeight<1||sourceHeight>MAX_SOURCE_DIMENSION||
                (long)sourceWidth*sourceHeight>MAX_SOURCE_PIXELS||width<1||width>MAX_DIMENSION||height<1||height>MAX_DIMENSION||
                (long)width*height*4!=b.remaining())throw new IOException("Invalid RGBA dimensions");
            int largest=Math.max(MAX_DIMENSION,Math.max(sourceWidth,sourceHeight));
            if(width!=Math.max(1,(long)sourceWidth*MAX_DIMENSION/largest)||
                height!=Math.max(1,(long)sourceHeight*MAX_DIMENSION/largest))
                throw new IOException("Invalid aspect-scaled RGBA dimensions");
            rgba=new byte[b.remaining()];b.get(rgba);
        }
    }
}
