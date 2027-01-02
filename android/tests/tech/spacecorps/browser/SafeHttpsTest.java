package tech.spacecorps.browser;
import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.zip.GZIPOutputStream;

/** No Android or external dependency; actual Java transport policies and bounded parser. */
public final class SafeHttpsTest {
    private static void check(boolean value,String what){if(!value)throw new AssertionError(what);}
    private static void deny(String address){try{SafeHttps.address(address);throw new AssertionError("accepted "+address);}catch(SafeHttps.Refused expected){}}
    private static byte[] latin(String text){return text.getBytes(StandardCharsets.ISO_8859_1);}
    private static void denyWire(String wire) throws Exception {try{SafeHttps.testResponse(SafeHttps.address("example.com"),latin(wire));throw new AssertionError("accepted invalid HTTP framing");}catch(IOException expected){}}
    private static java.nio.ByteBuffer gradientWire(){
        return java.nio.ByteBuffer.allocate(61).order(java.nio.ByteOrder.LITTLE_ENDIAN).putDouble(0).putDouble(0).putDouble(100).putDouble(20).putInt(3).putInt(0).putInt(0xff123456).putInt(45000).putInt(0xff57d6a0).putInt(100000).putInt(0xffdaeeff).put((byte)'X');
    }
    private static void denyGradient(java.nio.ByteBuffer b,int length){
        b.position(0);try{GradientWire.parse(b,length,32000);throw new AssertionError("Invalid gradient descriptor accepted");}catch(IllegalArgumentException expected){}
    }
    public static void main(String[] args) throws Exception {
        SafeHttps.testTrackerProtection();
        URI base=SafeHttps.address("Example.COM/a/b?old=1");
        check(base.toString().equals("https://example.com/a/b?old=1"),"canonical HTTPS");
        check(SafeHttps.link(base,"../next?q=2").toString().equals("https://example.com/next?q=2"),"relative navigation");
        check(SafeHttps.link(base,"//iana.org/x").toString().equals("https://iana.org/x"),"scheme relative HTTPS");
        for(String bad:new String[]{"http://example.com/","file:///x","//localhost/x","https://127.0.0.1/"}){try{SafeHttps.link(base,bad);throw new AssertionError("unsafe redirect accepted");}catch(SafeHttps.Refused expected){}}
        for(String bad:new String[]{"http://example.com/","file:///etc/passwd","javascript:alert(1)","https://name:pw@example.com/","https://localhost/","https://router.local/","https://127.0.0.1/","https://[::1]/","https://example.com:444/","https://foo.internal/"})deny(bad);
        for(String ip:new String[]{"0.0.0.0","10.0.0.1","127.0.0.1","169.254.1.1","100.64.0.1","172.16.0.1","192.168.1.1","192.0.2.1","198.18.0.1","198.51.100.1","203.0.113.1","224.0.0.1","::1","fc00::1","fe80::1","2001:db8::1","2002::1"})check(!SafeHttps.publicIp(InetAddress.getByName(ip)),"private/special IP accepted "+ip);
        check(SafeHttps.publicIp(InetAddress.getByName("93.184.216.34")),"public IPv4");
        check(SafeHttps.publicIp(InetAddress.getByName("2606:4700:4700::1111")),"public IPv6");
        SafeHttps.Cancel timeout=new SafeHttps.Cancel();Socket inert=new Socket();timeout.bind(inert);timeout.timeout();check(inert.isClosed(),"watchdog must close active socket");try{timeout.check();throw new AssertionError("deadline not enforced");}catch(SocketTimeoutException expected){}
        URI uri=SafeHttps.address("example.com");
        SafeHttps.Document a=SafeHttps.testResponse(uri,latin("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Length: 12\r\n\r\n<h1>Hi!</h1>"));
        check(new String(a.utf8,StandardCharsets.UTF_8).equals("<h1>Hi!</h1>"),"content length");
        SafeHttps.Document b=SafeHttps.testResponse(uri,latin("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"));
        check(b.plain&&Arrays.equals(b.utf8,latin("abcde")),"chunked plain response");
        ByteArrayOutputStream body=new ByteArrayOutputStream();try(GZIPOutputStream zip=new GZIPOutputStream(body)){zip.write(latin("<p>Static text</p>"));}
        ByteArrayOutputStream wire=new ByteArrayOutputStream();wire.write(latin("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: gzip\r\nContent-Length: "+body.size()+"\r\n\r\n"));body.writeTo(wire);
        check(new String(SafeHttps.testResponse(uri,wire.toByteArray()).utf8,StandardCharsets.UTF_8).equals("<p>Static text</p>"),"bounded gzip");
        denyWire("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nabc");
        denyWire("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\nabc");
        denyWire("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1\r\n\r\nx");
        denyWire("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 524289\r\n\r\n");
        denyWire("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\nX\r\nhello\r\n");
        denyWire("HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: 1\r\n\r\nx");
        check(SafeHttps.cssAddress(base,"../styles.css").toString().equals("https://example.com/styles.css"),"same-origin CSS");
        for(String bad:new String[]{"https://iana.org/styles.css","//iana.org/x","http://example.com/x","https://127.0.0.1/x"}){try{SafeHttps.cssAddress(base,bad);throw new AssertionError("unsafe stylesheet URI accepted");}catch(SafeHttps.Refused expected){}}
        check(Arrays.equals(SafeHttps.testCssResponse(latin("HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: 3\r\n\r\nx{}")),latin("x{}")),"typed CSS response");
        for(String bad:new String[]{"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 3\r\n\r\nx{}","HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: "+(SafeHttps.MAX_CSS+1)+"\r\n\r\n"}){try{SafeHttps.testCssResponse(latin(bad));throw new AssertionError("unsafe CSS MIME/size accepted");}catch(IOException expected){}}
        byte[] fullCss=new byte[SafeHttps.MAX_CSS];Arrays.fill(fullCss,(byte)' ');ByteArrayOutputStream fullWire=new ByteArrayOutputStream();fullWire.write(latin("HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: "+fullCss.length+"\r\n\r\n"));fullWire.write(fullCss);check(Arrays.equals(SafeHttps.testCssResponse(fullWire.toByteArray()),fullCss),"CSS exact 64 KiB boundary");
        check(SafeHttps.testResponse(uri,latin("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: style-src 'none'\r\nContent-Length: 3\r\n\r\n<p>")).csp,"CSP automatic resource denial signal");
        ByteArrayOutputStream larger=new ByteArrayOutputStream();try(GZIPOutputStream zip=new GZIPOutputStream(larger)){zip.write(new byte[SafeHttps.MAX_CSS+1]);}ByteArrayOutputStream cssWire=new ByteArrayOutputStream();cssWire.write(latin("HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Encoding: gzip\r\nContent-Length: "+larger.size()+"\r\n\r\n"));larger.writeTo(cssWire);try{SafeHttps.testCssResponse(cssWire.toByteArray());throw new AssertionError("CSS gzip decoded cap bypass");}catch(IOException expected){}
        java.nio.ByteBuffer g=gradientWire();g.position(0);GradientWire.Ramp ramp=GradientWire.parse(g,61,32000);
        check(ramp.colors.length==3&&ramp.colors[1]==0xff57d6a0&&ramp.offsets[1]==0.45f&&ramp.textBytes==1&&g.get()==(byte)'X',"exact gradient descriptor and text boundary");
        denyGradient(gradientWire().putInt(32,9),61);
        denyGradient(gradientWire().putDouble(0,Double.NaN),61);
        denyGradient(gradientWire().putDouble(16,0).putDouble(24,0),61);
        denyGradient(gradientWire().putInt(44,-1),61);
        denyGradient(gradientWire().putInt(48,0x0057d6a0),61);
        denyGradient(gradientWire(),59);
        denyGradient(gradientWire(),62);
        check(ImageRetention.overlaps(0,0,40,40,0,0,40,40),"fully covered candidate");
        check(ImageRetention.overlaps(-10,0,40,40,25,0,40,40),"partial ambiguous overlap");
        check(!ImageRetention.overlaps(0,0,40,40,40,0,40,40)&&!ImageRetention.overlaps(0,0,0,40,0,0,40,40),"exclusive edge and empty paint");
        check(ImageRetention.admits(0,0,ImageRetention.MAX_BYTES),"exact single bitmap bound");
        check(ImageRetention.admits(1,512*1024,512*1024),"two fitting bitmap slots");
        check(!ImageRetention.admits(1,673792,673792),"oversize second skipped");
        check(!ImageRetention.admits(2,2,4)&&!ImageRetention.admits(0,-1,4)&&!ImageRetention.admits(0,0,Integer.MAX_VALUE),"invalid retention state refused");
        check(SafeHttps.imageAddress(uri,"/img/p.png").toString().equals("https://example.com/img/p.png"),"same origin image");
        for(String bad:new String[]{"https://other.example.com/x.png","http://example.com/x.png","file:///tmp/x.png","https://127.0.0.1/x.png","https://user@example.com/x.png","data:image/png;base64,abc","/img/vector.svg","/dynamic-image"}){try{SafeHttps.imageAddress(uri,bad);throw new AssertionError("unsafe image address accepted");}catch(IOException expected){}}
        check(SafeHttps.testImageResponse(latin("HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\nContent-Length: 3\r\n\r\nabc")).format==3,"typed image packet");
        for(String bad:new String[]{"Content-Type: image/svg+xml\r\nContent-Length: 3","Content-Type: text/html\r\nContent-Length: 3","Content-Type: image/png\r\nContent-Encoding: gzip\r\nContent-Length: 3","Content-Type: image/png\r\nContent-Length: "+(SafeHttps.MAX_IMAGE+1)}) {try{SafeHttps.testImageResponse(latin("HTTP/1.1 200 OK\r\n"+bad+"\r\n\r\nabc"));throw new AssertionError("unsafe image MIME/size accepted");}catch(IOException expected){}}
        System.out.println("PASS: public HTTPS policy, relative links, DNS IP classes, exact/bounded HTTP framing, gzip MIME and size denial.");
        if(args.length==1&&args[0].equals("--public-css")){
            URI page=SafeHttps.address("https://play.spacecorps.tech/mods/");SafeHttps.Document actual=SafeHttps.fetch(page,new SafeHttps.Cancel());check(!actual.csp&&!actual.plain&&new String(actual.utf8,StandardCharsets.UTF_8).contains("Community mods"),"actual public CSS page");long deadline=SafeHttps.cssDeadline();byte[] primary=SafeHttps.fetchCss(actual.uri,"/style.css",deadline,new SafeHttps.Cancel()), secondary=SafeHttps.fetchCss(actual.uri,"style.css?v=5",deadline,new SafeHttps.Cancel());check(primary.length>100&&secondary.length>100,"actual same-origin CSS bytes");System.out.println("Actual HTTPS CSS verified: "+primary.length+" + "+secondary.length+" UTF-8 bytes.");
        }
        if(args.length==1&&args[0].equals("--public")){
            SafeHttps.Document actual=SafeHttps.fetch(uri,new SafeHttps.Cancel());String text=new String(actual.utf8,StandardCharsets.UTF_8);
            check(actual.uri.toString().equals("https://example.com/")&&text.contains("Example Domain"),"actual public HTTPS content");
            System.out.println("Actual HTTPS document verified: "+actual.uri+" "+actual.utf8.length+" UTF-8 bytes.");
        }
    }
}
