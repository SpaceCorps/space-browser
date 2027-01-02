package tech.spacecorps.browser;

import android.app.Activity;
import android.app.AlertDialog;
import android.os.Bundle;
import android.graphics.Canvas;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.content.Context;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.HorizontalScrollView;
import android.widget.FrameLayout;
import android.widget.TextView;
import java.net.URI;
import java.io.InputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.concurrent.*;

public final class MainActivity extends Activity {
    private static final int HISTORY_LIMIT=32, HISTORY_BYTES=1536*1024;
    private static final String[] ADDRESSES={"", "local:home", "local:layout", "local:guide"};
    private static final class State {
        final int local;final SafeHttps.Document remote;
        State(int local){this.local=local;this.remote=null;}
        State(SafeHttps.Document remote){this.local=0;this.remote=remote;}
        String address(){return remote==null?ADDRESSES[local]:remote.uri.toString();}
        int bytes(){return remote==null?0:remote.utf8.length+remote.sheets.length;}
        NativePage.Frame layout(int w,int h){return remote==null?NativePage.layout(local,w,h):NativePage.layout(remote,w,h);}
    }
    private static final class History { final State state;final PanPosition scroll;History(State s,PanPosition position){state=s;scroll=position;} }
    private static final class Retained {
        final State state;final ArrayDeque<History> back,forward;final PanPosition scroll;
        Retained(State s,ArrayDeque<History> b,ArrayDeque<History> f,PanPosition position){state=s;back=new ArrayDeque<>(b);forward=new ArrayDeque<>(f);scroll=position;}
    }
    private enum Action { INITIAL, NORMAL, BACK, FORWARD, REFLOW }
    private final ArrayDeque<History> backHistory=new ArrayDeque<>(),forwardHistory=new ArrayDeque<>();
    private final ThreadPoolExecutor worker=new ThreadPoolExecutor(1,1,0,TimeUnit.MILLISECONDS,new ArrayBlockingQueue<Runnable>(1),r->{Thread t=new Thread(r,"SpaceBrowser-page");t.setDaemon(true);return t;},new ThreadPoolExecutor.AbortPolicy());
    private State current=new State(1);
    private volatile int generation=0;
    private int renderedWidth=0,renderedHeight=0;
    private PanPosition initialScroll=PanPosition.ORIGIN;
    private float density;
    private EditText address;private TextView receipt;private HorizontalScrollView pan;private ScrollView scroll;private PageView pageView;private Button back,forward;
    private boolean ready=false,loading=false;private volatile boolean destroyed=false;
    private Future<?> active;private SafeHttps.Cancel cancel;
    private static final int MAX_IMAGE_SLOTS=ImageRetention.MAX_SLOTS, MAX_RETAINED_IMAGE_BYTES=ImageRetention.MAX_BYTES;
    private final ThreadPoolExecutor imageWorker=new ThreadPoolExecutor(1,1,0,TimeUnit.MILLISECONDS,new ArrayBlockingQueue<Runnable>(1),r->{Thread t=new Thread(r,"SpaceBrowser-visible-image");t.setDaemon(true);return t;},new ThreadPoolExecutor.AbortPolicy());
    private final HashMap<Integer,NativePage.ImagePaint> images=new HashMap<>();
    private final HashSet<Integer> attemptedImages=new HashSet<>(),paintedImages=new HashSet<>();
    private int retainedImageBytes,imageAttempts;
    private boolean imageInFlight;
    private Future<?> imageTask;private SafeHttps.Cancel imageCancel;
    private long imageDeadline;
    private String paintReceipt="";
    private void clearImages(){
        if(imageCancel!=null)imageCancel.stop();if(imageTask!=null)imageTask.cancel(true);imageWorker.purge();
        imageCancel=null;imageTask=null;imageInFlight=false;imageAttempts=0;imageDeadline=0;attemptedImages.clear();paintedImages.clear();
        for(NativePage.ImagePaint b:images.values())b.bitmap.recycle();images.clear();retainedImageBytes=0;paintReceipt="";if(pageView!=null)pageView.invalidate();
    }
    private boolean visiblePageRect(Rect visible){
        if(pageView==null||pan==null||scroll==null||!pageView.getLocalVisibleRect(visible))return false;
        // Independent clipping to actual host content offsets, on both axes.
        int x=pan.getScrollX(),y=scroll.getScrollY();
        return pan.getWidth()>0&&scroll.getHeight()>0&&visible.intersect(x,y,x+pan.getWidth(),y+scroll.getHeight())&&!visible.isEmpty();
    }
    private boolean visibleImage(NativePage.Command c){
        if(c.kind!=4||c.width<=0||c.height<=0)return false;
        Rect visible=new Rect();
        return visiblePageRect(visible)&&Rect.intersects(visible,new Rect(dp(c.x),dp(c.y),dp(c.x+c.width),dp(c.y+c.height)));
    }
    private void queueVisibleImage(){
        if(destroyed||loading||!ready||pageView.frame==null||pageView.token!=generation||current.remote==null||current.remote.plain||current.remote.csp||pageView.frame.basicStyle||imageInFlight||imageAttempts>=MAX_IMAGE_SLOTS||retainedImageBytes>=MAX_RETAINED_IMAGE_BYTES||paintReceipt.isEmpty())return;
        NativePage.Frame frame=pageView.frame;final URI origin=current.remote.uri;
        for(int i:frame.imageIndices){
            NativePage.Command c=frame.commands.get(i);if(attemptedImages.contains(i)||!visibleImage(c))continue;
            attemptedImages.add(i);try { SafeHttps.imageAddress(origin,c.text); } catch(SafeHttps.Refused ignored){continue;}
            if(imageDeadline==0)imageDeadline=SafeHttps.cssDeadline();
            if(System.nanoTime()>=imageDeadline)return;
            final int command=i,token=generation,available=MAX_RETAINED_IMAGE_BYTES-retainedImageBytes;
            final long deadline=imageDeadline;
            final SafeHttps.Cancel cancellation=new SafeHttps.Cancel();imageCancel=cancellation;imageInFlight=true;imageAttempts++;
            try{imageTask=imageWorker.submit(()->{
                Bitmap bitmap=null;int encoded=0,sourceWidth=0,sourceHeight=0;long rss=0;
                try{
                    SafeHttps.Image input=SafeHttps.fetchImage(origin,c.text,deadline,cancellation);encoded=input.encoded.length;
                    cancellation.check();if(generation!=token||destroyed)throw new java.io.IOException("Stale image");
                    DecodeBroker.Result result=DecodeBroker.decode(getApplicationContext(),input.format,input.encoded,token,()->destroyed?-1:generation,DecodeWire.DEADLINE_MS);
                    cancellation.check();if(result.decodedBytes>available||generation!=token||destroyed)throw new java.io.IOException("Image retention limit");
                    DecodeWire.PixelFrame raster=result.frame;sourceWidth=raster.sourceWidth;sourceHeight=raster.sourceHeight;rss=result.rssAfterKiB;
                    bitmap=Bitmap.createBitmap(raster.width,raster.height,Bitmap.Config.ARGB_8888);
                    if(bitmap.getAllocationByteCount()>available)throw new java.io.IOException("Image allocation limit");
                    // Straight RGBA from isolated Rust; setPixels performs native premultiplication.
                    // One bounded row, never an additional full-frame int array.
                    int[] row=new int[raster.width];for(int y=0;y<raster.height;y++){cancellation.check();for(int x=0;x<raster.width;x++){int at=(y*raster.width+x)*4;row[x]=((raster.rgba[at+3]&255)<<24)|((raster.rgba[at]&255)<<16)|((raster.rgba[at+1]&255)<<8)|(raster.rgba[at+2]&255);}bitmap.setPixels(row,0,row.length,0,y,row.length,1);}
                    cancellation.check();if(generation!=token||destroyed)throw new java.io.IOException("Stale image");
                }catch(java.io.IOException|RuntimeException|LinkageError|OutOfMemoryError failure){if(bitmap!=null)bitmap.recycle();bitmap=null;}
                final Bitmap finished=bitmap;final int wire=encoded,sw=sourceWidth,sh=sourceHeight;final long peek=rss;
                runOnUiThread(()->{
                    if(destroyed||generation!=token||pageView.frame!=frame||imageCancel!=cancellation){if(finished!=null)finished.recycle();return;}
                    imageInFlight=false;imageTask=null;imageCancel=null;
                    if(finished!=null){
                        int bytes=finished.getAllocationByteCount();
                        NativePage.ImagePaint fitted=null;
                        if(visibleImage(c)&&ImageRetention.admits(images.size(),retainedImageBytes,bytes)){
                            try{fitted=NativePage.ImagePaint.create(finished,c.x,c.y,c.width,c.height,c.imageFit);}
                            catch(RuntimeException|LinkageError|OutOfMemoryError failure){/* No retained mapping. */}
                        }
                        if(fitted!=null){
                            images.put(command,fitted);retainedImageBytes+=bytes;pageView.invalidate();
                            String detail=" · "+images.size()+" image(s), "+retainedImageBytes+" RGBA bytes";
                            receipt.setText(paintReceipt+detail);pageView.setContentDescription(paintReceipt+detail);
                            android.util.Log.i("SpaceBrowserImage","committed isolated raster: encoded="+wire+" source="+sw+"x"+sh+" output="+finished.getWidth()+"x"+finished.getHeight()+" retained="+retainedImageBytes+" workerPeakKiB="+peek);
                        }else finished.recycle();
                    }
                    queueVisibleImage();
                });
            });}catch(RejectedExecutionException error){imageInFlight=false;imageCancel=null;}
            return;
        }
    }
    private int dp(float value){return Math.round(value*density);}
    private Button button(String text,String label){Button b=new Button(this);b.setText(text);b.setContentDescription(label);b.setMinHeight(dp(48));b.setMinimumHeight(dp(48));b.setMinWidth(dp(48));b.setMinimumWidth(dp(48));b.setAllCaps(false);return b;}
    private PreviewIdentity previewIdentity(){
        try(InputStream input=getAssets().open("ci-preview.txt")){
            byte[] data=new byte[PreviewIdentity.MAX_BYTES+1];int used=0;
            while(used<data.length){
                int n=input.read(data,used,data.length-used);
                if(n<0)break;if(n==0)return null;used+=n;
            }
            if(used>PreviewIdentity.MAX_BYTES)return null;
            String version=getPackageManager().getPackageInfo(getPackageName(),0).versionName;
            return PreviewIdentity.parse(Arrays.copyOf(data,used),version);
        }catch(IOException|android.content.pm.PackageManager.NameNotFoundException error){return null;}
    }
    @Override public void onCreate(Bundle state){
        super.onCreate(state);density=getResources().getDisplayMetrics().density;
        getWindow().getDecorView().setSystemUiVisibility(getWindow().getDecorView().getSystemUiVisibility()|View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR|View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
        Object retained=getLastNonConfigurationInstance();if(retained instanceof Retained){Retained r=(Retained)retained;current=r.state;backHistory.addAll(r.back);forwardHistory.addAll(r.forward);initialScroll=r.scroll;}
        else if(state!=null){int id=state.getInt("localPage",1);if(id>=1&&id<=3){ current=new State(id);initialScroll=new PanPosition(state.getInt("scrollX",0),state.getInt("scroll",0));}}
        LinearLayout root=new LinearLayout(this);root.setOrientation(LinearLayout.VERTICAL);root.setFocusableInTouchMode(true);root.setBackgroundColor(Color.rgb(244,247,251));root.setOnApplyWindowInsetsListener((v,insets)->{v.setPadding(insets.getStableInsetLeft(),insets.getStableInsetTop(),insets.getStableInsetRight(),insets.getStableInsetBottom());return insets.consumeStableInsets();});
        LinearLayout chrome=new LinearLayout(this);chrome.setGravity(Gravity.CENTER_VERTICAL);chrome.setBackgroundColor(Color.rgb(232,239,247));chrome.setPadding(dp(4),0,dp(4),0);
        back=button("<","Back");back.setOnClickListener(v->goBack());chrome.addView(back,new LinearLayout.LayoutParams(dp(48),dp(48)));
        forward=button(">","Forward");forward.setOnClickListener(v->goForward());chrome.addView(forward,new LinearLayout.LayoutParams(dp(48),dp(48)));
        Button home=button("\u2302","Home");home.setOnClickListener(v->navigateLocal(1));chrome.addView(home,new LinearLayout.LayoutParams(dp(48),dp(48)));
        address=new EditText(this);address.setSingleLine(true);address.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(SafeHttps.MAX_URL)});address.setTextSize(14);address.setContentDescription("Page address");address.setText(current.address());address.setSelectAllOnFocus(true);address.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_VARIATION_URI|android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);address.setImeOptions(EditorInfo.IME_ACTION_GO);chrome.addView(address,new LinearLayout.LayoutParams(0,dp(48),1f));
        Button go=button("Go","Go to page");go.setOnClickListener(v->goAddress());chrome.addView(go,new LinearLayout.LayoutParams(dp(52),dp(48)));address.setOnEditorActionListener((v,action,event)->{if(action==EditorInfo.IME_ACTION_GO||(event!=null&&event.getKeyCode()==KeyEvent.KEYCODE_ENTER&&event.getAction()==KeyEvent.ACTION_UP)){goAddress();return true;}return false;});
        root.addView(chrome,new LinearLayout.LayoutParams(-1,dp(52)));
        receipt=new TextView(this);receipt.setTextSize(12);receipt.setSingleLine(false);receipt.setMaxLines(2);receipt.setEllipsize(android.text.TextUtils.TruncateAt.END);receipt.setTextColor(Color.rgb(35,55,80));receipt.setPadding(dp(12),dp(4),dp(12),dp(4));receipt.setText("Static HTTPS developer preview; JavaScript not supported.");
        PreviewIdentity preview=previewIdentity();
        if(preview==null)root.addView(receipt,new LinearLayout.LayoutParams(-1,dp(44)));
        else{
            // Same existing receipt height: no additional vertical chrome.
            LinearLayout status=new LinearLayout(this);status.setGravity(Gravity.CENTER_VERTICAL);
            status.addView(receipt,new LinearLayout.LayoutParams(0,dp(44),1f));
            Button about=button("About","About preview build");about.setMinHeight(0);about.setMinimumHeight(0);about.setPadding(0,0,0,0);about.setTextSize(12);
            about.setOnClickListener(v->new AlertDialog.Builder(this).setTitle("About Space Browser").setMessage(preview.message()).setPositiveButton("OK",null).show());
            status.addView(about,new LinearLayout.LayoutParams(dp(64),dp(44)));
            root.addView(status,new LinearLayout.LayoutParams(-1,dp(44)));
        }
        pan=new HorizontalScrollView(this);pan.setFillViewport(true);pan.setBackgroundColor(Color.WHITE);pan.setHorizontalScrollBarEnabled(true);
        // HorizontalScrollView measures its child with UNSPECIFIED width.
        // Use the packet's bounded page width when known; the outer viewport
        // still supplies CSS/media width, never the expanded content width.
        scroll=new ScrollView(this){@Override protected void onMeasure(int ws,int hs){
            if(View.MeasureSpec.getMode(ws)==View.MeasureSpec.UNSPECIFIED&&pageView!=null&&pageView.frame!=null)
                ws=View.MeasureSpec.makeMeasureSpec(dp(pageView.frame.pageWidth),View.MeasureSpec.EXACTLY);
            super.onMeasure(ws,hs);
        }};
        scroll.setFillViewport(false);scroll.setBackgroundColor(Color.WHITE);pageView=new PageView(this);scroll.addView(pageView,new ScrollView.LayoutParams(-1,-2));
        pan.addView(scroll,new FrameLayout.LayoutParams(-2,-1));root.addView(pan,new LinearLayout.LayoutParams(-1,0,1f));
        scroll.setOnScrollChangeListener((v,x,y,oldX,oldY)->{if(x!=oldX||y!=oldY)pageView.tapGesture.cancel();queueVisibleImage();});
        pan.setOnScrollChangeListener((v,x,y,oldX,oldY)->{if(x!=oldX||y!=oldY)pageView.tapGesture.cancel();queueVisibleImage();});
        pan.addOnLayoutChangeListener((v,l,t,r,b,ol,ot,or,ob)->{int width=Math.min(1600,Math.round((r-l)/density)),height=Math.min(1600,Math.round((b-t)/density));if(width>=160&&height>=64&&(width!=renderedWidth||height!=renderedHeight)){renderedWidth=width;renderedHeight=height;if(!loading){if(pageView.frame==null)start(current,null,Action.INITIAL,initialScroll);else start(current,null,Action.REFLOW,scrollPosition());}}});
        updateButtons();setContentView(root);root.requestFocus();root.requestApplyInsets();
    }
    private PanPosition scrollPosition(){return scroll==null||pan==null?PanPosition.ORIGIN:new PanPosition(pan.getScrollX(),scroll.getScrollY());}
    private void updateButtons(){back.setEnabled(loading||!backHistory.isEmpty());forward.setEnabled(!loading&&!forwardHistory.isEmpty());}
    private void stopWork(){clearImages();if(cancel!=null)cancel.stop();if(active!=null)active.cancel(true);worker.purge();cancel=null;active=null;}
    private void goAddress(){String input=address.getText().toString().trim();((InputMethodManager)getSystemService(INPUT_METHOD_SERVICE)).hideSoftInputFromWindow(address.getWindowToken(),0);address.clearFocus();for(int i=1;i<ADDRESSES.length;i++)if(ADDRESSES[i].equals(input)){navigateLocal(i);return;}
        try{URI uri=SafeHttps.address(input);start(null,uri,Action.NORMAL,PanPosition.ORIGIN);}catch(SafeHttps.Refused rejected){refuse(rejected.getMessage());}}
    private void refuse(String message){if(loading){stopWork();failed(++generation,"Navigation refused: "+message);}else{receipt.setText("Navigation refused: "+message);address.setText(current.address());}}
    private void navigateLocal(int id){if(id<1||id>3)return;if(!loading&&pageView.frame!=null&&current.remote==null&&current.local==id)return;start(new State(id),null,Action.NORMAL,PanPosition.ORIGIN);}
    private void openDestination(int id){NativePage.Frame f=pageView.frame;if(f==null||pageView.token!=generation||loading||!ready)return;String href=f.destination(id);if(href==null)return;
        if(current.remote==null){for(int i=1;i<ADDRESSES.length;i++)if(ADDRESSES[i].equals(href)){navigateLocal(i);return;}}
        try{URI base=current.remote==null?null:current.remote.uri;URI next=SafeHttps.link(base,href);if(base!=null&&base.equals(next)){receipt.setText("Same-document fragment links are not supported in this preview.");return;}start(null,next,Action.NORMAL,PanPosition.ORIGIN);}catch(SafeHttps.Refused rejected){refuse(rejected.getMessage());}}
    private void start(State target,URI uri,Action action,PanPosition restore){if(renderedWidth<160||renderedHeight<64||destroyed)return;stopWork();int token=++generation;loading=true;ready=false;cancel=new SafeHttps.Cancel();if(uri!=null){address.setText(uri.toString());receipt.setText("Loading "+uri.getHost()+" (HTTPS)...");}else receipt.setText("Preparing Rust page...");updateButtons();submit(token,target,uri,action,restore,renderedWidth,renderedHeight,cancel);}
    private void submit(int token,State target,URI uri,Action action,PanPosition restore,int width,int height,SafeHttps.Cancel cancellation){
        try{active=worker.submit(()->{try{State chosen=uri==null?target:new State(NativePage.loadStyles(SafeHttps.fetch(uri,cancellation),cancellation));cancellation.check();NativePage.Frame frame=chosen.layout(width,height);cancellation.check();runOnUiThread(()->complete(token,chosen,frame,action,restore,width,height,cancellation));}
            catch(SafeHttps.Refused error){runOnUiThread(()->failed(token,"Navigation refused: "+error.getMessage()));}
            catch(java.io.IOException error){runOnUiThread(()->failed(token,"Load failed: "+(error.getMessage()==null?"Network error.":error.getMessage())));}
            catch(RuntimeException|LinkageError failure){runOnUiThread(()->failed(token,"Load failed: This static page has no supported content or exceeds preview limits. JavaScript and most external resources are not supported."));}});
        }catch(RejectedExecutionException error){failed(token,"Load failed: Page worker busy; try again.");}}
    private void complete(int token,State chosen,NativePage.Frame frame,Action action,PanPosition restore,int width,int height,SafeHttps.Cancel cancellation){
        if(destroyed||token!=generation)return;
        if(width!=renderedWidth||height!=renderedHeight){submit(token,chosen,null,action,restore,renderedWidth,renderedHeight,cancellation);return;}
        if(action==Action.NORMAL){backHistory.addLast(new History(current,scrollPosition()));forwardHistory.clear();}
        else if(action==Action.BACK){if(backHistory.isEmpty()){failed(token,"History changed.");return;}backHistory.removeLast();forwardHistory.addLast(new History(current,scrollPosition()));}
        else if(action==Action.FORWARD){if(forwardHistory.isEmpty()){failed(token,"History changed.");return;}forwardHistory.removeLast();backHistory.addLast(new History(current,scrollPosition()));}
        current=chosen;trimHistory();loading=false;active=null;cancel=null;address.setText(current.address());updateButtons();
        android.view.ViewTreeObserver observer=pageView.getViewTreeObserver();observer.addOnGlobalLayoutListener(new android.view.ViewTreeObserver.OnGlobalLayoutListener(){public void onGlobalLayout(){if(pageView.getViewTreeObserver().isAlive())pageView.getViewTreeObserver().removeOnGlobalLayoutListener(this);if(generation==token&&pageView.frame==frame){PanPosition position=restore.clamp(pageView.getWidth(),pageView.getHeight(),pan.getWidth(),scroll.getHeight());pan.scrollTo(position.x,0);scroll.scrollTo(0,position.y);}}});
        pageView.setFrame(frame,token);receipt.setText("Page layout ready; preparing display...");
    }
    private void trimHistory(){int bytes=0;for(History h:backHistory)bytes+=h.state.bytes();for(History h:forwardHistory)bytes+=h.state.bytes();while(backHistory.size()+forwardHistory.size()>HISTORY_LIMIT||bytes>HISTORY_BYTES){History removed=backHistory.size()>=forwardHistory.size()?backHistory.pollFirst():forwardHistory.pollFirst();if(removed==null)break;bytes-=removed.state.bytes();}}
    private void failed(int token,String message){if(destroyed||token!=generation)return;loading=false;active=null;cancel=null;address.setText(current.address());if(pageView.frame!=null){pageView.token=token;pageView.announced=true;ready=true;}updateButtons();receipt.setText(message);}
    private boolean goBack(){if(loading){stopWork();int token=++generation;failed(token,"Navigation cancelled.");return true;}History h=backHistory.peekLast();if(h==null)return false;start(h.state,null,Action.BACK,h.scroll);return true;}
    private void goForward(){if(loading)return;History h=forwardHistory.peekLast();if(h!=null)start(h.state,null,Action.FORWARD,h.scroll);}
    @Override public void onBackPressed(){if(!goBack())super.onBackPressed();}
    @Override public Object onRetainNonConfigurationInstance(){return new Retained(current,backHistory,forwardHistory,scrollPosition());}
    @Override protected void onSaveInstanceState(Bundle state){state.putInt("localPage",current.remote==null?current.local:1);PanPosition position=current.remote==null?scrollPosition():PanPosition.ORIGIN;state.putInt("scrollX",position.x);state.putInt("scroll",position.y);super.onSaveInstanceState(state);}
    @Override protected void onDestroy(){destroyed=true;stopWork();worker.shutdownNow();imageWorker.shutdownNow();super.onDestroy();}
    private final class PageView extends View {
        final Paint paint=NativePage.textPaint();NativePage.Frame frame;int token;boolean announced;final TapGesture tapGesture=new TapGesture();
        PageView(Context context){super(context);setClickable(true);setWillNotDraw(false);setBackgroundColor(Color.WHITE);setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);}
        void setFrame(NativePage.Frame f,int t){frame=f;token=t;tapGesture.cancel();announced=false;int height=f==null?dp(200):dp(f.pageHeight);setLayoutParams(new ScrollView.LayoutParams(-1,height));setContentDescription("Rust static page");requestLayout();scroll.requestLayout();pan.requestLayout();invalidate();}
        @Override protected void onMeasure(int widthSpec,int heightSpec){int desiredW=frame==null?dp(360):dp(frame.pageWidth),desiredH=frame==null?dp(200):dp(frame.pageHeight);setMeasuredDimension(resolveSize(desiredW,widthSpec),resolveSize(desiredH,heightSpec));}
        @Override protected void onDraw(Canvas canvas){super.onDraw(canvas);if(frame==null)return;canvas.save();canvas.scale(density,density);Rect clip=canvas.getClipBounds();int textPaints=0,gradientPaints=0;
            for(int index=0;index<frame.commands.size();index++){NativePage.Command c=frame.commands.get(index);if(c.width<=0||c.height<=0||c.x+c.width<=clip.left||c.x>=clip.right||c.y+c.height<=clip.top||c.y>=clip.bottom)continue;paint.setShader(null);paint.setColor(c.color);if(c.kind==1||c.kind==3||c.kind==4){NativePage.ImagePaint b=c.kind==4?images.get(index):null;if(b!=null&&!b.bitmap.isRecycled()){paint.setColor(Color.WHITE);paint.setFilterBitmap(true);b.draw(canvas,paint);if(paintedImages.add(index))android.util.Log.i("SpaceBrowserImage","actual canvas raster paint: box="+c.width+"x"+c.height+" output="+b.bitmap.getWidth()+"x"+b.bitmap.getHeight()+" retained="+retainedImageBytes);}else frame.drawSolid(index,canvas,paint);}else{canvas.save();canvas.clipRect(c.x,c.y,c.x+c.width,c.y+c.height);paint.setTextSize(c.size);Paint.FontMetrics fm=paint.getFontMetrics();float baseline=c.y+(c.height-(fm.descent-fm.ascent))/2-fm.ascent;if(c.gradient!=null){paint.setShader(c.gradient);if(!c.text.trim().isEmpty())gradientPaints++;}canvas.drawText(c.text,c.x,baseline,paint);paint.setShader(null);canvas.restore();textPaints++;}}
            canvas.restore();if(!announced&&textPaints>0){announced=true;int count=frame.commands.size(),captured=token,actualGradientPaints=gradientPaints;boolean basic=frame.basicStyle,baseRestricted=frame.baseRestricted,positioningFallback=frame.positioningFallback,inlineFallback=frame.inlineFallback,gradientFallback=frame.gradientFallback;post(()->{if(generation==captured&&!loading){ready=true;String label="Rust rendered "+current.address()+" \u00b7 "+count+" commands"+(basic?" (basic styles)":"")+(baseRestricted?" (relative links disabled: base URL)":"")+(positioningFallback?" (unsupported positioning fallback)":"")+(inlineFallback?" (partial inline boxes)":"")+(gradientFallback?" (unsupported gradient text)":"")+(current.remote!=null&&current.remote.sheets.length>0?" \u00b7 "+(current.remote.sheets[0]&255)+" CSS fetched, "+frame.linkedApplied+" CSS applied":"");if(actualGradientPaints>0){label+=" · "+actualGradientPaints+" gradient text paint(s)";android.util.Log.i("SpaceBrowserGradient","actual canvas gradient text glyph paint: runs="+actualGradientPaints);}paintReceipt=label;receipt.setText(label);setContentDescription(label);if(frame.page==2&&current.remote==null)android.util.Log.i("SpaceBrowserPan","actual canvas local layout: viewport="+frame.width+"x"+frame.viewportHeight+" page="+frame.pageWidth+"x"+frame.pageHeight+" scrollPx="+pan.getScrollX()+","+scroll.getScrollY());queueVisibleImage();}});}}
        private int destinationAt(float x,float y){if(frame==null||token!=generation||loading||!ready||!Float.isFinite(x)||!Float.isFinite(y))return 0;Rect visible=new Rect();if(!visiblePageRect(visible)||!visible.contains((int)Math.floor(x*density),(int)Math.floor(y*density)))return 0;for(int i=frame.commands.size()-1;i>=0;i--){NativePage.Command c=frame.commands.get(i);if(c.contains(x,y))return c.destination;}return 0;}
        @Override public boolean onTouchEvent(MotionEvent event){
            if(frame==null||token!=generation||loading||!ready){tapGesture.cancel();return false;}
            int action=event.getActionMasked(),count=event.getPointerCount();
            // No multi-touch or canceled pointer stream may turn into a tap.
            if(count!=1||action==MotionEvent.ACTION_POINTER_DOWN||action==MotionEvent.ACTION_POINTER_UP||action==MotionEvent.ACTION_CANCEL){tapGesture.cancel();return true;}
            int pointer=event.getPointerId(0),sx=pan.getScrollX(),sy=scroll.getScrollY();
            float x=event.getX(),y=event.getY(),slop=ViewConfiguration.get(getContext()).getScaledTouchSlop();
            if(action==MotionEvent.ACTION_DOWN){tapGesture.begin(token,pointer,count,x,y,sx,sy,destinationAt(x/density,y/density));return true;}
            if(action!=MotionEvent.ACTION_MOVE&&action!=MotionEvent.ACTION_UP){tapGesture.cancel();return true;}
            // A batched excursion beyond slop must also cancel, even when the
            // final sample returns to the press point. Excess history fails closed.
            int history=event.getHistorySize();if(history>TapGesture.MAX_HISTORY){tapGesture.cancel();return true;}
            for(int i=0;i<history;i++)tapGesture.sample(token,pointer,count,event.getHistoricalX(0,i),event.getHistoricalY(0,i),sx,sy,slop);
            if(action==MotionEvent.ACTION_MOVE){tapGesture.sample(token,pointer,count,x,y,sx,sy,slop);return true;}
            int id=destinationAt(x/density,y/density);if(tapGesture.finish(token,pointer,count,x,y,sx,sy,slop,id)){performClick();openDestination(id);}
            return true;
        }
        private Rect visibleLink(int destination){if(frame==null||token!=generation||loading||!ready)return null;Rect visible=new Rect();if(!visiblePageRect(visible))return null;for(NativePage.Command c:frame.commands){if((c.kind!=2&&c.kind!=5)||c.destination!=destination||c.width<=0||c.height<=0)continue;Rect r=new Rect(dp(c.x),dp(c.y),dp(c.x+c.width),dp(c.y+c.height));if(r.intersect(visible)&&!r.isEmpty()&&destinationAt(r.exactCenterX()/density,r.exactCenterY()/density)==destination)return r;}return null;}
        private String linkLabel(int destination){String href=frame.destination(destination);if("local:home".equals(href))return "Open home";if("local:layout".equals(href))return "Open layout laboratory";if("local:guide".equals(href))return "Open preview guide";for(NativePage.Command c:frame.commands){if(c.destination==destination&&(c.kind==2||c.kind==5)&&!c.text.trim().isEmpty()){String text=c.text.trim();return "Open "+text.substring(0,Math.min(80,text.length()));}}return "Open page link";}
        private int virtualId(int destination){return (token&0xfffff)*512+destination;}
        private int linkId(int id){if(id<0||frame==null||token!=generation||loading)return 0;int link=id%512;return id==virtualId(link)&&link>=1&&link<=frame.destinations.size()?link:0;}
        private final android.view.accessibility.AccessibilityNodeProvider links=new android.view.accessibility.AccessibilityNodeProvider(){
            @Override public android.view.accessibility.AccessibilityNodeInfo createAccessibilityNodeInfo(int id){
                if(id==HOST_VIEW_ID){android.view.accessibility.AccessibilityNodeInfo host=android.view.accessibility.AccessibilityNodeInfo.obtain(PageView.this);PageView.this.onInitializeAccessibilityNodeInfo(host);if(frame!=null){int count=0;for(int d=1;d<=frame.destinations.size()&&count<32;d++)if(visibleLink(d)!=null){host.addChild(PageView.this,virtualId(d));count++;}}return host;}
                int d=linkId(id);if(d==0)return null;Rect bounds=visibleLink(d);if(bounds==null)return null;android.view.accessibility.AccessibilityNodeInfo node=android.view.accessibility.AccessibilityNodeInfo.obtain();node.setSource(PageView.this,id);node.setParent(PageView.this);node.setPackageName(getContext().getPackageName());node.setClassName(Button.class.getName());node.setEnabled(true);node.setFocusable(true);node.setClickable(true);node.setVisibleToUser(true);node.setContentDescription(linkLabel(d));node.setBoundsInParent(bounds);int[] offset=new int[2];getLocationOnScreen(offset);bounds.offset(offset[0],offset[1]);node.setBoundsInScreen(bounds);node.addAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK);return node;}
            @Override public boolean performAction(int id,int action,Bundle args){int d=linkId(id);if(d>0&&action==android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK&&visibleLink(d)!=null){openDestination(d);return true;}return false;}
        };
        @Override public android.view.accessibility.AccessibilityNodeProvider getAccessibilityNodeProvider(){return links;}
        @Override public boolean performClick(){super.performClick();return true;}
    }
}
