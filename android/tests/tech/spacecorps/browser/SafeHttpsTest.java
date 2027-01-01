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
    public static void main(String[] args) throws Exception {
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
        System.out.println("PASS: public HTTPS policy, relative links, DNS IP classes, exact/bounded HTTP framing, gzip MIME and size denial.");
        if(args.length==1&&args[0].equals("--public")){
            SafeHttps.Document actual=SafeHttps.fetch(uri,new SafeHttps.Cancel());String text=new String(actual.utf8,StandardCharsets.UTF_8);
            check(actual.uri.toString().equals("https://example.com/")&&text.contains("Example Domain"),"actual public HTTPS content");
            System.out.println("Actual HTTPS document verified: "+actual.uri+" "+actual.utf8.length+" UTF-8 bytes.");
        }
    }
}
