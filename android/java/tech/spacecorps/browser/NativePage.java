package tech.spacecorps.browser;

import android.graphics.Paint;
import android.graphics.Typeface;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

final class NativePage {
    static final int MAX_PACKET = 1024 * 1024;
    static final int MAX_COMMANDS = 4096, MAX_LINKS=256, MAX_EXTENT=32000, REMOTE=4;
    // Layout can run on a bounded worker, and every thread owns its own Paint metrics.
    private static final ThreadLocal<Paint> METRICS = new ThreadLocal<Paint>() { @Override protected Paint initialValue(){return textPaint();} };
    static { System.loadLibrary("space_browser_android"); }
    private NativePage() {}
    static Paint textPaint() {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.SUBPIXEL_TEXT_FLAG);
        paint.setTypeface(Typeface.DEFAULT);
        return paint;
    }
    static int measure(byte[] bytes, int font) {
        if (Thread.currentThread().isInterrupted() || bytes.length > 4096 || font < 1 || font > 512) return -1;
        Paint paint=METRICS.get();paint.setTextSize(font);
        float width = paint.measureText(new String(bytes, StandardCharsets.UTF_8));
        return Float.isFinite(width) && width >= 0 && width <= 12000 ? (int)Math.ceil(width) : -1;
    }
    private static native byte[] render(int page, int width, int height);
    private static native byte[] renderRemote(byte[] source, boolean plain, int width, int height);
    static final class Command {
        final int kind, x, y, width, height, color, size, destination;
        final String text;
        Command(ByteBuffer bytes,int linkCount) {
            kind=bytes.getInt(); x=bytes.getInt(); y=bytes.getInt(); width=bytes.getInt(); height=bytes.getInt(); color=bytes.getInt(); size=bytes.getInt(); destination=bytes.getInt();
            int length=bytes.getInt();
            if (kind<1||kind>3||x< -MAX_EXTENT||x>MAX_EXTENT||y< -MAX_EXTENT||y>MAX_EXTENT||width<0||width>MAX_EXTENT||height<0||height>MAX_EXTENT||size<0||size>512||destination<0||destination>linkCount||length<0||length>4096||length>bytes.remaining()||(kind==2&&size==0)) throw new IllegalArgumentException("Invalid paint command");
            byte[] data=new byte[length]; bytes.get(data); text=new String(data, StandardCharsets.UTF_8);
        }
        boolean contains(float px, float py) { return px>=x && px<x+width && py>=y && py<y+height; }
    }
    static final class Frame {
        final int page, width, viewportHeight, pageHeight;
        final List<Command> commands;
        final List<String> destinations;
        final boolean basicStyle,baseRestricted;
        Frame(byte[] packet, int expectedPage, int expectedWidth, int expectedHeight) {
            if(packet==null||packet.length<36||packet.length>MAX_PACKET) throw new IllegalArgumentException("No supported Rust page content or preview limit exceeded.");
            ByteBuffer bytes=ByteBuffer.wrap(packet).order(ByteOrder.LITTLE_ENDIAN);
            if(bytes.getInt()!=0x53424131||bytes.getInt()!=2) throw new IllegalArgumentException("Unsupported paint packet");
            page=bytes.getInt(); width=bytes.getInt(); viewportHeight=bytes.getInt(); pageHeight=bytes.getInt(); int count=bytes.getInt(),linkCount=bytes.getInt(),flags=bytes.getInt();
            if(page!=expectedPage||width!=expectedWidth||viewportHeight!=expectedHeight||pageHeight<viewportHeight||pageHeight>MAX_EXTENT||count<1||count>MAX_COMMANDS||linkCount<0||linkCount>MAX_LINKS||(flags&~3)!=0) throw new IllegalArgumentException("Invalid paint header");
            basicStyle=(flags&1)!=0;baseRestricted=(flags&2)!=0;
            ArrayList<Command> list=new ArrayList<>(count);
            for(int i=0;i<count;i++) { if(bytes.remaining()<36) throw new IllegalArgumentException("Truncated paint packet"); list.add(new Command(bytes,linkCount)); }
            ArrayList<String> links=new ArrayList<>(linkCount);
            for(int i=0;i<linkCount;i++){if(bytes.remaining()<4)throw new IllegalArgumentException("Truncated link table");int n=bytes.getInt();if(n<1||n>SafeHttps.MAX_URL||n>bytes.remaining())throw new IllegalArgumentException("Invalid link length");byte[] data=new byte[n];bytes.get(data);links.add(new String(data,StandardCharsets.UTF_8));}
            if(bytes.hasRemaining()) throw new IllegalArgumentException("Trailing paint data");
            commands=Collections.unmodifiableList(list);destinations=Collections.unmodifiableList(links);
        }
        String destination(int id){return id>=1&&id<=destinations.size()?destinations.get(id-1):null;}
    }
    static Frame layout(int page, int width, int height) { return new Frame(render(page,width,height),page,width,height); }
    static Frame layout(SafeHttps.Document document,int width,int height){return new Frame(renderRemote(document.utf8,document.plain,width,height),REMOTE,width,height);}
}
