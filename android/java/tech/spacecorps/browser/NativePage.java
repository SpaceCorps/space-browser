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
    static final int MAX_PACKET = 256 * 1024;
    static final int MAX_COMMANDS = 1024;
    private static final Paint METRICS = textPaint();
    static { System.loadLibrary("space_browser_android"); }
    private NativePage() {}
    static Paint textPaint() {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.SUBPIXEL_TEXT_FLAG);
        paint.setTypeface(Typeface.DEFAULT);
        return paint;
    }
    // Synchronous JNI callback from the same UI thread that requested layout.
    static int measure(byte[] bytes, int font) {
        if (bytes.length > 4096 || font < 1 || font > 512) return -1;
        METRICS.setTextSize(font);
        float width = METRICS.measureText(new String(bytes, StandardCharsets.UTF_8));
        return Float.isFinite(width) && width >= 0 && width <= 12000 ? (int)Math.ceil(width) : -1;
    }
    private static native byte[] render(int page, int width, int height);
    static final class Command {
        final int kind, x, y, width, height, color, size, destination;
        final String text;
        Command(ByteBuffer bytes) {
            kind=bytes.getInt(); x=bytes.getInt(); y=bytes.getInt(); width=bytes.getInt(); height=bytes.getInt(); color=bytes.getInt(); size=bytes.getInt(); destination=bytes.getInt();
            int length=bytes.getInt();
            if (kind<1||kind>3||x< -12000||x>12000||y< -12000||y>12000||width<0||width>12000||height<0||height>12000||size<0||size>512||destination<0||destination>3||length<0||length>4096||length>bytes.remaining()||(kind==2&&size==0)) throw new IllegalArgumentException("Invalid paint command");
            byte[] data=new byte[length]; bytes.get(data); text=new String(data, StandardCharsets.UTF_8);
        }
        boolean contains(float px, float py) { return px>=x && px<x+width && py>=y && py<y+height; }
    }
    static final class Frame {
        final int page, width, viewportHeight, pageHeight;
        final List<Command> commands;
        Frame(byte[] packet, int expectedPage, int expectedWidth, int expectedHeight) {
            if(packet==null||packet.length<28||packet.length>MAX_PACKET) throw new IllegalArgumentException("No Rust display list");
            ByteBuffer bytes=ByteBuffer.wrap(packet).order(ByteOrder.LITTLE_ENDIAN);
            if(bytes.getInt()!=0x53424131||bytes.getInt()!=1) throw new IllegalArgumentException("Unsupported paint packet");
            page=bytes.getInt(); width=bytes.getInt(); viewportHeight=bytes.getInt(); pageHeight=bytes.getInt(); int count=bytes.getInt();
            if(page!=expectedPage||width!=expectedWidth||viewportHeight!=expectedHeight||pageHeight<viewportHeight||pageHeight>12000||count<1||count>MAX_COMMANDS) throw new IllegalArgumentException("Invalid paint header");
            ArrayList<Command> list=new ArrayList<>(count);
            for(int i=0;i<count;i++) { if(bytes.remaining()<36) throw new IllegalArgumentException("Truncated paint packet"); list.add(new Command(bytes)); }
            if(bytes.hasRemaining()) throw new IllegalArgumentException("Trailing paint data");
            commands=Collections.unmodifiableList(list);
        }
    }
    static Frame layout(int page, int width, int height) { return new Frame(render(page,width,height),page,width,height); }
}
