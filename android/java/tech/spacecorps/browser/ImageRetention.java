package tech.spacecorps.browser;

/** Current-view bitmap retention only. Transient transport and isolated
 * decoding memory have their own bounded budgets and are not an RSS quota. */
final class ImageRetention {
    static final int MAX_SLOTS=2, MAX_BYTES=1024*1024;
    private ImageRetention(){}
    /** Exclusive-edge rectangle intersection, widened before arithmetic. */
    static boolean overlaps(int x,int y,int w,int h,int qx,int qy,int qw,int qh){
        return w>0&&h>0&&qw>0&&qh>0&&
            (long)x+w>qx&&(long)qx+qw>x&&(long)y+h>qy&&(long)qy+qh>y;
    }
    static boolean admits(int slots,int retained,int allocation){
        return slots>=0&&slots<MAX_SLOTS&&retained>=0&&retained<=MAX_BYTES
            &&allocation>0&&allocation<=MAX_BYTES-retained;
    }
}
