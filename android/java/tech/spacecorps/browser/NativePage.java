package tech.spacecorps.browser;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.LinearGradient;
import android.graphics.Shader;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.io.ByteArrayOutputStream;
import java.io.IOException;

final class NativePage {
    static final int MAX_PACKET = 1024 * 1024;
    static final int MAX_COMMANDS = 4096, MAX_LINKS=256, MAX_IMAGES=16, MAX_GRADIENT_COMMANDS=GradientWire.MAX_COMMANDS, MAX_EXTENT=PaintHeader.MAX_EXTENT, REMOTE=4;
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
    private static native byte[] renderRemote(byte[] source, boolean plain, byte[] sheets, int width, int height);
    private static native byte[] stylesheetPlan(byte[] source);
    private static native double[] mapImage(int sw,int sh,int x,int y,int width,int height,int mode,int px,int py);
    private static void word(ByteArrayOutputStream out,int v){for(int i=0;i<4;i++)out.write(v>>>(i*8));}
    static SafeHttps.Document loadStyles(SafeHttps.Document document,SafeHttps.Cancel cancel) throws IOException {
        if(document.plain||document.csp)return document;
        byte[] raw=stylesheetPlan(document.utf8);if(raw==null||raw.length<4||raw.length>4+SafeHttps.MAX_CSS_REQUESTS*(8+SafeHttps.MAX_URL))return document;
        ByteBuffer plan=ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);int count=plan.getInt();if(count<0||count>SafeHttps.MAX_CSS_REQUESTS)return document;
        ArrayList<Integer> ids=new ArrayList<>(count);ArrayList<String> hrefs=new ArrayList<>(count);int last=-1;
        for(int i=0;i<count;i++){if(plan.remaining()<8)return document;int id=plan.getInt(),n=plan.getInt();if(id<=last||n<=0||n>SafeHttps.MAX_URL||n>plan.remaining())return document;last=id;byte[] b=new byte[n];plan.get(b);ids.add(id);hrefs.add(new String(b,StandardCharsets.UTF_8));}
        if(plan.hasRemaining())return document;
        long deadline=SafeHttps.cssDeadline();ByteArrayOutputStream out=new ByteArrayOutputStream();word(out,0);int loaded=0;
        for(int i=0;i<count;i++){cancel.check();if(System.nanoTime()>=deadline)break;try{byte[] css=SafeHttps.fetchCss(document.uri,hrefs.get(i),deadline,cancel);if(css.length==0||css.length>SafeHttps.MAX_CSS)continue;word(out,ids.get(i));word(out,css.length);out.write(css,0,css.length);loaded++;}catch(IOException skipped){cancel.check();}}
        if(loaded==0)return document;byte[] packet=out.toByteArray();packet[0]=(byte)loaded;return document.withSheets(packet);
    }
    static final class Command {
        final int kind, x, y, width, height, color, size, destination;
        final String text;
        final LinearGradient gradient;
        final PaintHeader.ImageFit imageFit;
        Command(ByteBuffer bytes,int linkCount,int version) {
            kind=bytes.getInt(); x=bytes.getInt(); y=bytes.getInt(); width=bytes.getInt(); height=bytes.getInt(); color=bytes.getInt(); size=bytes.getInt(); destination=bytes.getInt();
            int length=bytes.getInt();
            if (kind<1||kind>5||x< -MAX_EXTENT||x>MAX_EXTENT||y< -MAX_EXTENT||y>MAX_EXTENT||width<0||width>MAX_EXTENT||height<0||height>MAX_EXTENT||size<0||size>512||destination<0||destination>linkCount||length<0||length>(kind==5?GradientWire.MAX_DESCRIPTOR+GradientWire.MAX_TEXT:4096)||length>bytes.remaining()||((kind==2||kind==5)&&size==0)||(kind==5&&(width==0||height==0))||(kind==4&&(size!=0||width==0||height==0))) throw new IllegalArgumentException("Invalid paint command");
            int contentLength=length;
            imageFit=kind==4?PaintHeader.ImageFit.read(bytes,version,length,SafeHttps.MAX_URL):null;
            if(kind==4&&version>=PaintHeader.IMAGE_FIT_VERSION)contentLength-=PaintHeader.ImageFit.BYTES;
            LinearGradient shader=null;
            if(kind==5){
                if(color!=0xffffffff)throw new IllegalArgumentException("Invalid gradient color");
                GradientWire.Ramp ramp=GradientWire.parse(bytes,length,MAX_EXTENT);
                contentLength=ramp.textBytes;
                shader=new LinearGradient(ramp.x1,ramp.y1,ramp.x2,ramp.y2,ramp.colors,ramp.offsets,Shader.TileMode.CLAMP);
            }
            gradient=shader;
            byte[] data=new byte[contentLength]; bytes.get(data); text=new String(data, StandardCharsets.UTF_8);
        }
        boolean contains(float px, float py) { return px>=x && px<x+width && py>=y && py<y+height; }
    }
    /** One retained bitmap plus a fixed-size paint transform from shared Rust geometry. */
    static final class ImagePaint {
        final Bitmap bitmap;
        private final Matrix matrix;
        private final RectF destination;
        private ImagePaint(Bitmap bitmap,Matrix matrix,RectF destination){
            this.bitmap=bitmap;this.matrix=matrix;this.destination=destination;
        }
        static ImagePaint create(Bitmap bitmap,int x,int y,int width,int height,PaintHeader.ImageFit fit){
            if(bitmap==null||bitmap.isRecycled()||fit==null||bitmap.getWidth()<1||bitmap.getWidth()>512
                    ||bitmap.getHeight()<1||bitmap.getHeight()>512||width<1||width>MAX_EXTENT
                    ||height<1||height>MAX_EXTENT||x< -MAX_EXTENT||x>MAX_EXTENT||y< -MAX_EXTENT||y>MAX_EXTENT)
                throw new IllegalArgumentException("Invalid retained raster");
            RectF box=new RectF(x,y,x+width,y+height);
            // Preserve the established v5/default Fill draw without a geometry conversion.
            if(fit.mode==PaintHeader.ImageFit.FILL)return new ImagePaint(bitmap,null,box);
            double[] e=mapImage(bitmap.getWidth(),bitmap.getHeight(),x,y,width,height,fit.mode,fit.x,fit.y);
            if(e==null||e.length!=8)throw new IllegalArgumentException("Raster mapping refused");
            for(double value:e)if(!Double.isFinite(value))throw new IllegalArgumentException("Nonfinite raster mapping");
            if(e[0]<0||e[1]<0||e[2]>bitmap.getWidth()||e[3]>bitmap.getHeight()
                    ||e[0]>=e[2]||e[1]>=e[3]||e[4]<x||e[5]<y||e[6]>x+width||e[7]>y+height
                    ||e[4]>=e[6]||e[5]>=e[7])throw new IllegalArgumentException("Raster mapping outside bounds");
            RectF source=new RectF((float)e[0],(float)e[1],(float)e[2],(float)e[3]);
            RectF dest=new RectF((float)e[4],(float)e[5],(float)e[6],(float)e[7]);
            Matrix matrix=new Matrix();
            if(source.isEmpty()||dest.isEmpty()||!matrix.setRectToRect(source,dest,Matrix.ScaleToFit.FILL))
                throw new IllegalArgumentException("Unrepresentable raster mapping");
            float[] values=new float[9];matrix.getValues(values);
            for(float value:values)if(!Float.isFinite(value))throw new IllegalArgumentException("Nonfinite raster transform");
            return new ImagePaint(bitmap,matrix,dest);
        }
        void draw(Canvas canvas,Paint paint){
            if(matrix==null){canvas.drawBitmap(bitmap,null,destination,paint);return;}
            int save=canvas.save();
            try{canvas.clipRect(destination);canvas.drawBitmap(bitmap,matrix,paint);}
            finally{canvas.restoreToCount(save);}
        }
    }
    static final class Frame {
        final int page, width, viewportHeight, pageWidth, pageHeight;
        final List<Command> commands;
        final List<Integer> imageIndices;
        final List<String> destinations;
        final boolean basicStyle,baseRestricted,positioningFallback,inlineFallback,gradientFallback;
        final int linkedApplied,roundedCount;
        private final Path[] rounded;
        Frame(byte[] packet, int expectedPage, int expectedWidth, int expectedHeight) {
            if(packet==null||packet.length<PaintHeader.BYTES||packet.length>MAX_PACKET) throw new IllegalArgumentException("No supported Rust page content or preview limit exceeded.");
            ByteBuffer bytes=ByteBuffer.wrap(packet).order(ByteOrder.LITTLE_ENDIAN);
            PaintHeader header=new PaintHeader(bytes,expectedPage,expectedWidth,expectedHeight,MAX_COMMANDS,MAX_LINKS);
            page=header.page; width=header.width; viewportHeight=header.height; pageWidth=header.pageWidth; pageHeight=header.pageHeight;
            int count=header.count,linkCount=header.linkCount,flags=header.flags;
            basicStyle=(flags&1)!=0;baseRestricted=(flags&2)!=0;linkedApplied=(flags>>>2)&3;positioningFallback=(flags&16)!=0;inlineFallback=(flags&32)!=0;gradientFallback=(flags&64)!=0;
            if(linkedApplied>SafeHttps.MAX_CSS_REQUESTS||(basicStyle&&linkedApplied!=0)||(page!=REMOTE&&linkedApplied!=0))throw new IllegalArgumentException("Invalid linked stylesheet receipt");
            ArrayList<Command> list=new ArrayList<>(count);
            ArrayList<Integer> imageIds=new ArrayList<>();int gradients=0;for(int i=0;i<count;i++) { if(bytes.remaining()<36) throw new IllegalArgumentException("Truncated paint packet"); if(bytes.getInt(bytes.position())==5&&gradients>=MAX_GRADIENT_COMMANDS)throw new IllegalArgumentException("Gradient command limit"); Command c=new Command(bytes,linkCount,header.version);if(c.kind==4){if(page!=REMOTE||imageIds.size()>=MAX_IMAGES)throw new IllegalArgumentException("Invalid image candidate count");imageIds.add(i);}if(c.kind==5&&++gradients>MAX_GRADIENT_COMMANDS)throw new IllegalArgumentException("Gradient command limit");list.add(c); }
            ArrayList<String> links=new ArrayList<>(linkCount);
            for(int i=0;i<linkCount;i++){if(bytes.remaining()<4)throw new IllegalArgumentException("Truncated link table");int n=bytes.getInt();if(n<1||n>SafeHttps.MAX_URL||n>bytes.remaining())throw new IllegalArgumentException("Invalid link length");byte[] data=new byte[n];bytes.get(data);links.add(new String(data,StandardCharsets.UTF_8));}
            if(header.version==PaintHeader.VERSION){
                roundedCount=PaintHeader.RoundedFill.count(bytes,count);
                rounded=new Path[count];
                int previous=-1;
                for(int i=0;i<roundedCount;i++){
                    int index=bytes.getInt();
                    if(index<=previous||index>=count)throw new IllegalArgumentException("Invalid rounded index");
                    Command c=list.get(index);
                    if(c.kind!=1||c.size!=0||!c.text.isEmpty())throw new IllegalArgumentException("Invalid rounded fill command");
                    float[] radii=PaintHeader.RoundedFill.radii(bytes,c.width,c.height);
                    Path path=new Path();
                    path.addRoundRect(new RectF(c.x,c.y,c.x+c.width,c.y+c.height),radii,Path.Direction.CW);
                    rounded[index]=path;
                    previous=index;
                }
            }else{roundedCount=0;rounded=null;}
            if(bytes.hasRemaining()) throw new IllegalArgumentException("Trailing paint data");
            // Rust emitted only proven eligible resources. Independently refuse
            // any later intersecting paint command before considering viewport
            // visibility; no need to interpret uncertain alpha or stacking.
            ArrayList<Integer> unobscured=new ArrayList<>(imageIds.size());
            for(int index:imageIds){Command c=list.get(index);boolean clear=true;for(int j=index+1;j<list.size();j++){Command q=list.get(j);if(ImageRetention.overlaps(c.x,c.y,c.width,c.height,q.x,q.y,q.width,q.height)){clear=false;break;}}if(clear)unobscured.add(index);}
            commands=Collections.unmodifiableList(list);imageIndices=Collections.unmodifiableList(unobscured);destinations=Collections.unmodifiableList(links);
        }
        void drawSolid(int index,Canvas canvas,Paint paint){
            Command c=commands.get(index);
            Path path=rounded==null?null:rounded[index];
            if(path==null){canvas.drawRect(c.x,c.y,c.x+c.width,c.y+c.height,paint);return;}
            canvas.drawPath(path,paint);
        }
        String destination(int id){return id>=1&&id<=destinations.size()?destinations.get(id-1):null;}
    }
    static Frame layout(int page, int width, int height) { return new Frame(render(page,width,height),page,width,height); }
    static Frame layout(SafeHttps.Document document,int width,int height){Frame frame=new Frame(renderRemote(document.utf8,document.plain,document.sheets,width,height),REMOTE,width,height);int fetched=document.sheets.length==0?0:document.sheets[0]&255;if(frame.linkedApplied>fetched)throw new IllegalArgumentException("Linked stylesheet receipt does not match fetched resources");return frame;}
}
