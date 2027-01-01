package tech.spacecorps.browser;

import android.app.Activity;
import android.os.Bundle;
import android.graphics.Canvas;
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
import android.widget.TextView;
import java.util.ArrayDeque;

public final class MainActivity extends Activity {
    private static final int HISTORY_LIMIT=32;
    private static final String[] ADDRESSES={"", "local:home", "local:layout", "local:guide"};
    private final ArrayDeque<History> history=new ArrayDeque<>();
    private static final class History { final int page,scroll; History(int p,int s){ page=p;scroll=s; } }
    private int page=1, pendingScroll=0, generation=0, renderedWidth=0, renderedHeight=0;
    private float density;
    private EditText address;
    private TextView receipt;
    private ScrollView scroll;
    private PageView pageView;
    private Button back;
    private boolean ready=false;
    private int dp(float value){return Math.round(value*density);}
    private Button button(String text,String label){ Button b=new Button(this);b.setText(text);b.setContentDescription(label);b.setMinHeight(dp(48));b.setMinimumHeight(dp(48));b.setMinWidth(dp(48));b.setMinimumWidth(dp(48));b.setAllCaps(false);return b; }
    @Override public void onCreate(Bundle state){
        super.onCreate(state); density=getResources().getDisplayMetrics().density;
        if(state!=null){int saved=state.getInt("page",1);if(saved>=1&&saved<=3)page=saved;pendingScroll=Math.max(0,state.getInt("scroll",0));int[] pages=state.getIntArray("history-pages"), offsets=state.getIntArray("history-scrolls");if(pages!=null&&offsets!=null&&pages.length==offsets.length&&pages.length<=HISTORY_LIMIT){for(int i=0;i<pages.length;i++){if(pages[i]>=1&&pages[i]<=3)history.addLast(new History(pages[i],Math.max(0,offsets[i])));}}}
        LinearLayout root=new LinearLayout(this);root.setOrientation(LinearLayout.VERTICAL);root.setFocusableInTouchMode(true);root.setBackgroundColor(Color.rgb(244,247,251));root.setOnApplyWindowInsetsListener((v,insets)->{v.setPadding(insets.getStableInsetLeft(),insets.getStableInsetTop(),insets.getStableInsetRight(),insets.getStableInsetBottom());return insets.consumeStableInsets();});
        LinearLayout chrome=new LinearLayout(this);chrome.setGravity(Gravity.CENTER_VERTICAL);chrome.setBackgroundColor(Color.rgb(232,239,247));chrome.setPadding(dp(6),0,dp(6),0);
        back=button("‹","Back"); back.setOnClickListener(v->goBack()); chrome.addView(back,new LinearLayout.LayoutParams(dp(48),dp(48)));
        Button home=button("⌂","Home");home.setOnClickListener(v->navigate(1,true));chrome.addView(home,new LinearLayout.LayoutParams(dp(48),dp(48)));
        address=new EditText(this);address.setSingleLine(true);address.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(64)});address.setTextSize(14);address.setContentDescription("Local page address");address.setText(ADDRESSES[page]);address.setSelectAllOnFocus(true);address.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_VARIATION_URI);address.setImeOptions(EditorInfo.IME_ACTION_GO);chrome.addView(address,new LinearLayout.LayoutParams(0,dp(48),1f));
        Button go=button("Go","Go to local page");go.setOnClickListener(v->goAddress());chrome.addView(go,new LinearLayout.LayoutParams(dp(56),dp(48)));address.setOnEditorActionListener((v,action,event)->{if(action==EditorInfo.IME_ACTION_GO||(event!=null&&event.getKeyCode()==KeyEvent.KEYCODE_ENTER&&event.getAction()==KeyEvent.ACTION_UP)){goAddress();return true;}return false;});
        root.addView(chrome,new LinearLayout.LayoutParams(-1,dp(52)));
        receipt=new TextView(this);receipt.setTextSize(12);receipt.setSingleLine(true);receipt.setEllipsize(android.text.TextUtils.TruncateAt.END);receipt.setTextColor(Color.rgb(35,55,80));receipt.setPadding(dp(12),dp(5),dp(12),dp(5));receipt.setText("Android developer preview · local pages only");root.addView(receipt,new LinearLayout.LayoutParams(-1,dp(30)));
        scroll=new ScrollView(this);scroll.setFillViewport(false);scroll.setBackgroundColor(Color.rgb(244,247,251));pageView=new PageView(this);scroll.addView(pageView,new ScrollView.LayoutParams(-1,dp(200)));root.addView(scroll,new LinearLayout.LayoutParams(-1,0,1f));
        scroll.addOnLayoutChangeListener((v,l,t,r,b,ol,ot,or,ob)->{int width=Math.round((r-l)/density),height=Math.round((b-t)/density);if(width>=160&&height>=64&&(width!=renderedWidth||height!=renderedHeight)){if(ready)pendingScroll=scroll.getScrollY();renderedWidth=width;renderedHeight=height;reload();}});
        back.setEnabled(!history.isEmpty()); setContentView(root);root.requestFocus();root.requestApplyInsets();
    }
    private void goAddress(){String input=address.getText().toString().trim();for(int i=1;i<ADDRESSES.length;i++){if(ADDRESSES[i].equals(input)){((InputMethodManager)getSystemService(INPUT_METHOD_SERVICE)).hideSoftInputFromWindow(address.getWindowToken(),0);address.clearFocus();navigate(i,true);return;}}receipt.setText("Only local:home, local:layout and local:guide are supported.");address.setText(ADDRESSES[page]);}
    private void navigate(int target,boolean record){if(target<1||target>3||target==page)return;if(record){if(history.size()==HISTORY_LIMIT)history.removeFirst();history.addLast(new History(page,scroll.getScrollY()));}page=target;pendingScroll=0;address.setText(ADDRESSES[page]);back.setEnabled(!history.isEmpty());reload();}
    private boolean goBack(){if(history.isEmpty())return false;History h=history.removeLast();page=h.page;pendingScroll=h.scroll;address.setText(ADDRESSES[page]);back.setEnabled(!history.isEmpty());reload();return true;}
    @Override public void onBackPressed(){if(!goBack())super.onBackPressed();}
    @Override protected void onSaveInstanceState(Bundle state){state.putInt("page",page);state.putInt("scroll",scroll.getScrollY());int[] pages=new int[history.size()],offsets=new int[history.size()];int i=0;for(History h:history){pages[i]=h.page;offsets[i++]=h.scroll;}state.putIntArray("history-pages",pages);state.putIntArray("history-scrolls",offsets);super.onSaveInstanceState(state);}
    private void reload(){if(renderedWidth<160||renderedHeight<64)return;ready=false;int token=++generation;receipt.setText("Preparing Rust local page…");try{NativePage.Frame frame=NativePage.layout(page,Math.min(1600,renderedWidth),Math.min(1600,renderedHeight));int restore=pendingScroll;android.view.ViewTreeObserver observer=pageView.getViewTreeObserver();observer.addOnGlobalLayoutListener(new android.view.ViewTreeObserver.OnGlobalLayoutListener(){public void onGlobalLayout(){if(pageView.getViewTreeObserver().isAlive())pageView.getViewTreeObserver().removeOnGlobalLayoutListener(this);if(generation==token)scroll.scrollTo(0,restore);}});pageView.setFrame(frame,token);}catch(RuntimeException|LinkageError failure){pageView.setFrame(null,token);receipt.setText("Rust preview could not render this local page.");}}
    private final class PageView extends View {
        final Paint paint=NativePage.textPaint();
        NativePage.Frame frame;int token;boolean announced;float downX,downY;
        PageView(Context context){super(context);setWillNotDraw(false);setClickable(true);setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);}
        // ScrollView measures its child with UNSPECIFIED height. A plain View's default
        // measurement may then collapse to zero even with a nonzero layout parameter.
        @Override protected void onMeasure(int widthSpec,int heightSpec){int desiredWidth=frame==null?dp(320):dp(frame.width);int desiredHeight=frame==null?dp(200):dp(frame.pageHeight);setMeasuredDimension(resolveSize(desiredWidth,widthSpec),resolveSize(desiredHeight,heightSpec));}
        void setFrame(NativePage.Frame f,int t){frame=f;token=t;announced=false;int height=f==null?dp(200):dp(f.pageHeight);setLayoutParams(new ScrollView.LayoutParams(-1,height));requestLayout();setContentDescription("Local Rust page");invalidate();}
        @Override public void onDraw(Canvas canvas){super.onDraw(canvas);if(frame==null)return;canvas.save();canvas.scale(density,density);Rect clip=canvas.getClipBounds();int textPaints=0;
            for(NativePage.Command c:frame.commands){if(c.width<=0||c.height<=0||c.x+c.width<=clip.left||c.x>=clip.right||c.y+c.height<=clip.top||c.y>=clip.bottom)continue;paint.setColor(c.color);if(c.kind==1||c.kind==3){canvas.drawRect(c.x,c.y,c.x+c.width,c.y+c.height,paint);}else{canvas.save();canvas.clipRect(c.x,c.y,c.x+c.width,c.y+c.height);paint.setTextSize(c.size);Paint.FontMetrics fm=paint.getFontMetrics();float baseline=c.y+(c.height-(fm.descent-fm.ascent))/2-fm.ascent;canvas.drawText(c.text,c.x,baseline,paint);canvas.restore();textPaints++;}}
            canvas.restore();if(!announced&&textPaints>0){announced=true;int count=frame.commands.size(),captured=token,shown=frame.page;post(()->{if(generation==captured){ready=true;String label="Rust rendered "+ADDRESSES[shown]+" · "+count+" commands";receipt.setText(label);setContentDescription(label);}});}}
        @Override public boolean onTouchEvent(MotionEvent event){if(frame==null)return false;if(event.getAction()==MotionEvent.ACTION_DOWN){downX=event.getX();downY=event.getY();return true;}if(event.getAction()==MotionEvent.ACTION_UP){float slop=ViewConfiguration.get(getContext()).getScaledTouchSlop();if(Math.abs(event.getX()-downX)<=slop&&Math.abs(event.getY()-downY)<=slop){float x=event.getX()/density,y=event.getY()/density;int target=destinationAt(x,y);if(target>0){performClick();navigate(target,true);}}return true;}return true;}
        // Expose the real visible Rust link geometry as virtual accessible controls.
        private int destinationAt(float x,float y){if(frame==null)return 0;for(int i=frame.commands.size()-1;i>=0;i--){NativePage.Command c=frame.commands.get(i);if(c.contains(x,y))return c.destination;}return 0;}
        private Rect visibleLink(int destination){if(frame==null)return null;Rect visible=new Rect();if(!getLocalVisibleRect(visible))return null;for(NativePage.Command c:frame.commands){if(c.kind!=2||c.destination!=destination||c.width<=0||c.height<=0)continue;Rect r=new Rect(dp(c.x),dp(c.y),dp(c.x+c.width),dp(c.y+c.height));if(r.intersect(visible)&&!r.isEmpty()&&destinationAt(r.exactCenterX()/density,r.exactCenterY()/density)==destination)return r;}return null;}
        private String linkLabel(int destination){return destination==1?"Open home":destination==2?"Open layout laboratory":"Open preview guide";}
        private final android.view.accessibility.AccessibilityNodeProvider links=new android.view.accessibility.AccessibilityNodeProvider(){
            @Override public android.view.accessibility.AccessibilityNodeInfo createAccessibilityNodeInfo(int id){
                if(id==HOST_VIEW_ID){android.view.accessibility.AccessibilityNodeInfo host=android.view.accessibility.AccessibilityNodeInfo.obtain(PageView.this);PageView.this.onInitializeAccessibilityNodeInfo(host);for(int d=1;d<=3;d++)if(visibleLink(d)!=null)host.addChild(PageView.this,d);return host;}
                if(id<1||id>3)return null;Rect bounds=visibleLink(id);if(bounds==null)return null;android.view.accessibility.AccessibilityNodeInfo node=android.view.accessibility.AccessibilityNodeInfo.obtain();node.setSource(PageView.this,id);node.setParent(PageView.this);node.setPackageName(getContext().getPackageName());node.setClassName(Button.class.getName());node.setEnabled(true);node.setFocusable(true);node.setClickable(true);node.setVisibleToUser(true);node.setContentDescription(linkLabel(id));node.setBoundsInParent(bounds);int[] offset=new int[2];getLocationOnScreen(offset);bounds.offset(offset[0],offset[1]);node.setBoundsInScreen(bounds);node.addAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK);return node;
            }
            @Override public boolean performAction(int id,int action,Bundle args){if(id>=1&&id<=3&&action==android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK&&visibleLink(id)!=null){navigate(id,true);return true;}return false;}
        };
        @Override public android.view.accessibility.AccessibilityNodeProvider getAccessibilityNodeProvider(){return links;}
        @Override public boolean performClick(){super.performClick();return true;}
    }
}
