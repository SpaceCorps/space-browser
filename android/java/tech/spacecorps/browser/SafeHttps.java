package tech.spacecorps.browser;

import java.io.*;
import java.net.*;
import java.nio.ByteBuffer;
import java.nio.charset.*;
import java.util.*;
import java.util.concurrent.*;
import javax.net.ssl.*;

/** A bounded, explicit top-level HTTPS transport. No WebView, cookies, proxy, auth or local access. */
final class SafeHttps {
    static final int MAX_BODY = 512 * 1024, MAX_URL = 2048;
    static final int MAX_CSS = 64 * 1024, MAX_CSS_REQUESTS=2, MAX_IMAGE=256*1024;
    private enum Resource { PAGE, CSS, IMAGE }
    static final long CSS_PHASE_MS=6000;
    private static final int MAX_HEADERS = 32 * 1024, MAX_LINE = 8192, MAX_REDIRECTS = 4;
    private static final long TOTAL_MS = 25000;
    private static final ThreadPoolExecutor DNS = new ThreadPoolExecutor(1,1,0,TimeUnit.MILLISECONDS,
            new ArrayBlockingQueue<Runnable>(1), r -> {Thread t = new Thread(r,"SpaceBrowser-DNS");t.setDaemon(true);return t;},
            new ThreadPoolExecutor.AbortPolicy());
    private static final ScheduledThreadPoolExecutor WATCHDOG = new ScheduledThreadPoolExecutor(1,r->{Thread t=new Thread(r,"SpaceBrowser-deadline");t.setDaemon(true);return t;});
    static { WATCHDOG.setRemoveOnCancelPolicy(true); }
    private SafeHttps() {}
    static final class Refused extends IOException { private static final long serialVersionUID=1L; Refused(String message){super(message);} }
    static final class Document {
        final URI uri;
        final byte[] utf8;
        final boolean plain, csp;
        final byte[] sheets;
        Document(URI uri,byte[] utf8,boolean plain,boolean csp){this(uri,utf8,plain,csp,new byte[0]);}
        Document(URI uri,byte[] utf8,boolean plain,boolean csp,byte[] sheets){this.uri=uri;this.utf8=utf8;this.plain=plain;this.csp=csp;this.sheets=sheets;}
        Document withSheets(byte[] data){return new Document(uri,utf8,plain,csp,data);}
    }
    /** Cancellation closes the actual socket; bounded DNS work is not duplicated. */
    static final class Cancel {
        private boolean cancelled,timedOut;
        private Socket socket;
        synchronized void bind(Socket next) throws IOException {if(cancelled){next.close();throw new InterruptedIOException("Cancelled");}socket=next;}
        synchronized void clear(Socket current){if(socket==current||socket!=null&&socket.isClosed())socket=null;}
        synchronized void closeSocket(){if(socket!=null)try{socket.close();}catch(IOException ignored){}}
        synchronized void stop(){cancelled=true;closeSocket();}
        synchronized void timeout(){timedOut=true;stop();}
        synchronized void check() throws InterruptedIOException {if(timedOut)throw new SocketTimeoutException("Page time limit.");if(cancelled||Thread.currentThread().isInterrupted())throw new InterruptedIOException("Cancelled");}
    }
    static URI address(String value) throws Refused {
        if(value==null)throw new Refused("Enter a public HTTPS address.");
        value=value.trim();if(value.isEmpty()||value.length()>MAX_URL)throw new Refused("Address length limit.");
        if(!value.matches("^[A-Za-z][A-Za-z0-9+.-]*:.*"))value="https://"+value;
        try{return canonical(new URI(value));}catch(URISyntaxException e){throw new Refused("Invalid HTTPS address.");}
    }
    static URI link(URI base,String href) throws Refused {
        if(href==null||href.isEmpty()||href.length()>MAX_URL)throw new Refused("Invalid link.");
        try {URI next=new URI(href.trim());return canonical(base==null?next:base.resolve(next));}
        catch(URISyntaxException|IllegalArgumentException e){throw new Refused("Invalid HTTPS link.");}
    }
    private static URI canonical(URI input) throws Refused {
        if(!"https".equalsIgnoreCase(input.getScheme())||input.isOpaque()||input.getRawUserInfo()!=null||input.getHost()==null||
                (input.getPort()!=-1&&input.getPort()!=443))throw new Refused("Only public HTTPS addresses are supported.");
        String host=input.getHost().toLowerCase(Locale.ROOT);
        // No IP literals, single labels, or private/reserved naming schemes. DNS results are checked again.
        if(host.length()>253||!host.matches("[a-z0-9.-]+")||!host.contains(".")||host.startsWith(".")||host.endsWith(".")||host.matches("[0-9.]+"))throw new Refused("Public DNS host required.");
        for(String label:host.split("\\."))if(label.isEmpty()||label.length()>63||label.startsWith("-")||label.endsWith("-"))throw new Refused("Invalid public host.");
        for(String suffix:new String[]{".localhost",".local",".lan",".internal",".home",".onion",".test",".invalid",".example",".arpa"})if(host.endsWith(suffix))throw new Refused("Private or reserved host refused.");
        String path=input.getRawPath(); if(path==null||path.isEmpty())path="/";
        String address="https://"+host+path+(input.getRawQuery()==null?"":"?"+input.getRawQuery());
        if(address.length()>MAX_URL||!address.chars().allMatch(c->c>=33&&c<=126))throw new Refused("Address must be encoded HTTPS text.");
        try{return new URI(address).normalize();}catch(URISyntaxException e){throw new Refused("Invalid HTTPS address.");}
    }
    // BEGIN GENERATED TRACKER HOSTS (privacy/tracker-hosts.tsv)
    private static final String[] TRACKER_EXACT = {
        "api-eu.mixpanel.com",
        "api-in.mixpanel.com",
        "api-js.mixpanel.com",
        "api.eu.amplitude.com",
        "api.mixpanel.com",
        "api.segment.io",
        "api2.amplitude.com",
        "browser-intake-ap1-datadoghq.com",
        "browser-intake-ap2-datadoghq.com",
        "browser-intake-datadoghq.com",
        "browser-intake-datadoghq.eu",
        "browser-intake-uk1-datadoghq.com",
        "browser-intake-us3-datadoghq.com",
        "browser-intake-us5-datadoghq.com",
        "events.eu1.segmentapis.com",
    };
    private static final String[] TRACKER_SUFFIX = {
        "google-analytics.com",
    };
    // END GENERATED TRACKER HOSTS
    // canonical() already accepts only lower-case, ordinary DNS names; a trailing
    // dot is refused there rather than rewritten. Never compare URL text or query.
    private static boolean trackerBlocked(URI uri) {
        return trackerHostBlocked(uri.getHost());
    }
    private static boolean trackerHostBlocked(String host) {
        if(Arrays.binarySearch(TRACKER_EXACT,host)>=0)return true;
        for(String suffix:TRACKER_SUFFIX){
            if(host.equals(suffix)||(host.length()>suffix.length()&&host.endsWith(suffix)&&
                    host.charAt(host.length()-suffix.length()-1)=='.'))return true;
        }
        return false;
    }
    static boolean publicIp(InetAddress ip) {
        if(ip.isAnyLocalAddress()||ip.isLoopbackAddress()||ip.isLinkLocalAddress()||ip.isSiteLocalAddress()||ip.isMulticastAddress())return false;
        byte[] b=ip.getAddress();int a=b[0]&255,c=b[1]&255,d=b[2]&255;
        if(b.length==4){
            // IANA special-use, CGNAT, link-local, private, documentation, benchmark and multicast/reserved.
            return a!=0&&a!=10&&a!=127&&a<224&&!(a==100&&c>=64&&c<=127)&&!(a==169&&c==254)&&!(a==172&&c>=16&&c<=31)&&
                    !(a==192&&(c==168||c==0||(c==88&&d==99)))&&!(a==198&&(c==18||c==19||(c==51&&d==100)))&&!(a==203&&c==0&&d==113);
        }
        if(b.length!=16||(a&0xe0)!=0x20)return false; // only global-unicast 2000::/3
        // Reject IPv6 special-use ranges, documentation and transition tunnels.
        return !(a==0x20&&c==0x01&&d<2)&&!(a==0x20&&c==0x01&&d==0x0d&&(b[3]&255)==0xb8)&&!(a==0x20&&c==0x02)&&!(a==0x3f&&c==0xff);
    }
    private static int remaining(long deadline) throws IOException {long ms=TimeUnit.NANOSECONDS.toMillis(deadline-System.nanoTime());if(ms<=0)throw new SocketTimeoutException("Page time limit.");return (int)Math.min(8000,Math.max(1,ms));}
    private static InetAddress[] resolve(String host,long deadline,Cancel cancel) throws IOException {
        cancel.check();Future<InetAddress[]> task;
        try{task=DNS.submit(()->InetAddress.getAllByName(host));}catch(RejectedExecutionException e){throw new IOException("DNS is busy; try again.");}
        try{InetAddress[] ips=task.get(Math.min(5000,remaining(deadline)),TimeUnit.MILLISECONDS);if(ips.length==0||ips.length>16)throw new Refused("DNS response limit.");for(InetAddress ip:ips)if(!publicIp(ip))throw new Refused("Private or reserved network refused.");return ips;}
        catch(InterruptedException e){Thread.currentThread().interrupt();throw new InterruptedIOException("Cancelled");}
        catch(TimeoutException e){throw new SocketTimeoutException("DNS time limit.");}
        catch(ExecutionException e){throw new IOException("Public host lookup failed.");}
        finally{task.cancel(true);DNS.purge();}
    }
    static Document fetch(URI first,Cancel cancel) throws IOException {
        return fetch(first,cancel,SafeHttps::sendOne);
    }
    private static Document fetch(URI first,Cancel cancel,HopTransport transport) throws IOException {
        final long deadline=System.nanoTime()+TimeUnit.MILLISECONDS.toNanos(TOTAL_MS);
        // Independent absolute deadline across DNS, TCP, TLS handshake, socket writes and response.
        // Closing the actual socket interrupts even a peer that trickles handshake records forever.
        ScheduledFuture<?> watchdog=WATCHDOG.schedule(cancel::timeout,TOTAL_MS,TimeUnit.MILLISECONDS);
        try{URI uri=canonical(first);Set<URI> visited=new HashSet<>();
            for(int hops=0;hops<=MAX_REDIRECTS;hops++){
                cancel.check();remaining(deadline);if(!visited.add(uri))throw new Refused("Redirect loop.");
                Response response=fetchOne(uri,deadline,cancel,Resource.PAGE,transport);cancel.check();remaining(deadline);
                if(response.redirect!=null){if(hops==MAX_REDIRECTS)throw new Refused("Redirect limit.");uri=link(uri,response.redirect);continue;}
                Document document=decode(uri,response);cancel.check();remaining(deadline);return document;
            }
            throw new Refused("Redirect limit.");
        }finally{watchdog.cancel(false);}
    }
    static long cssDeadline(){return System.nanoTime()+TimeUnit.MILLISECONDS.toNanos(CSS_PHASE_MS);}
    static URI cssAddress(URI document,String href) throws Refused {
        URI destination=link(document,href);
        if(!canonical(document).getHost().equals(destination.getHost()))throw new Refused("Cross-origin stylesheet refused.");
        return destination;
    }
    static byte[] fetchCss(URI document, String href, long deadline, Cancel cancel) throws IOException {
        return fetchCss(document,href,deadline,cancel,SafeHttps::sendOne);
    }
    private static byte[] fetchCss(URI document,String href,long deadline,Cancel cancel,HopTransport transport) throws IOException {
        URI uri=cssAddress(document,href);Set<URI> visited=new HashSet<>();
        long nanos=deadline-System.nanoTime();if(nanos<=0)throw new SocketTimeoutException("Stylesheet phase limit.");
        ScheduledFuture<?> watchdog=WATCHDOG.schedule(cancel::closeSocket,nanos,TimeUnit.NANOSECONDS);
        try{for(int hops=0;hops<=2;hops++){
            cancel.check();remaining(deadline);if(!visited.add(uri))throw new Refused("Stylesheet redirect loop.");
            Response response=fetchOne(uri,deadline,cancel,Resource.CSS,transport);cancel.check();remaining(deadline);
            if(response.redirect!=null){if(hops==2)throw new Refused("Stylesheet redirect limit.");uri=cssAddress(document,link(uri,response.redirect).toString());continue;}
            byte[] data=decodeText(response,MAX_CSS);cancel.check();remaining(deadline);return data;
        }throw new Refused("Stylesheet redirect limit.");}finally{watchdog.cancel(false);}
    }
    static final class Image {
        final int format;final byte[] encoded;
        Image(int format,byte[] encoded){this.format=format;this.encoded=encoded;}
    }
    static URI imageAddress(URI document,String href) throws Refused {
        URI destination=link(document,href);
        if(!canonical(document).getHost().equals(destination.getHost()))throw new Refused("Cross-origin image refused.");
        String path=destination.getRawPath().toLowerCase(Locale.ROOT);
        if(!path.endsWith(".png")&&!path.endsWith(".jpg")&&!path.endsWith(".jpeg")&&!path.endsWith(".webp"))throw new Refused("Unsupported static raster path.");
        return destination;
    }
    static Image fetchImage(URI document,String href,long deadline,Cancel cancel) throws IOException {
        return fetchImage(document,href,deadline,cancel,SafeHttps::sendOne);
    }
    private static Image fetchImage(URI document,String href,long deadline,Cancel cancel,HopTransport transport) throws IOException {
        URI uri=imageAddress(document,href);Set<URI> visited=new HashSet<>();
        long nanos=deadline-System.nanoTime();if(nanos<=0)throw new SocketTimeoutException("Image phase limit.");
        ScheduledFuture<?> watchdog=WATCHDOG.schedule(cancel::timeout,nanos,TimeUnit.NANOSECONDS);
        try{for(int hops=0;hops<=2;hops++){
            cancel.check();remaining(deadline);if(!visited.add(uri))throw new Refused("Image redirect loop.");
            Response response=fetchOne(uri,deadline,cancel,Resource.IMAGE,transport);cancel.check();remaining(deadline);
            if(response.redirect!=null){if(hops==2)throw new Refused("Image redirect limit.");uri=imageAddress(document,link(uri,response.redirect).toString());continue;}
            return image(response);
        }throw new Refused("Image redirect limit.");}finally{watchdog.cancel(false);}
    }
    private static Image image(Response r)throws IOException{
        if(r.body==null||r.body.length<1||r.body.length>MAX_IMAGE||r.type==null||r.encoding!=null&&!r.encoding.equalsIgnoreCase("identity"))throw new Refused("Invalid bounded image response.");
        String mime=r.type.split(";",2)[0].trim().toLowerCase(Locale.ROOT);
        int format=mime.equals("image/png")?1:mime.equals("image/jpeg")?2:mime.equals("image/webp")?3:0;
        if(format==0)throw new Refused("Unsupported image MIME.");
        return new Image(format,r.body);
    }
    // All three real resource loops use this admission boundary for every hop.
    // The test transport seam is private and cannot be selected by a page or caller.
    private interface HopTransport {
        Response send(URI uri,long deadline,Cancel cancel,Resource resource) throws IOException;
    }
    private static Response fetchOne(URI uri,long deadline,Cancel cancel,Resource resource,HopTransport transport) throws IOException {
        if(trackerBlocked(uri))throw new Refused("Tracker blocked.");
        return transport.send(uri,deadline,cancel,resource);
    }
    private static Response sendOne(URI uri,long deadline,Cancel cancel,Resource resource) throws IOException {
        InetAddress[] ips=resolve(uri.getHost(),deadline,cancel);IOException failure=null;
        for(InetAddress ip:ips){
            cancel.check();Socket raw=new Socket(Proxy.NO_PROXY);cancel.bind(raw);
            try{
                raw.connect(new InetSocketAddress(ip,443),Math.min(4000,remaining(deadline)));if(!ip.equals(raw.getInetAddress()))throw new Refused("Pinned address mismatch.");
                raw.setSoTimeout(remaining(deadline));
                // Connect to the checked DNS IP, but retain the original DNS hostname for SNI and TLS verification.
                SSLSocketFactory factory=(SSLSocketFactory)SSLSocketFactory.getDefault();
                try(SSLSocket tls=(SSLSocket)factory.createSocket(raw,uri.getHost(),443,true)){
                    // Keep cancellation bound to the raw TCP socket: closing it interrupts TLS without waiting for close_notify.
                    SSLParameters params=tls.getSSLParameters();params.setEndpointIdentificationAlgorithm("HTTPS");
                    params.setServerNames(Collections.singletonList(new SNIHostName(uri.getHost())));ArrayList<String> modern=new ArrayList<>();for(String protocol:tls.getSupportedProtocols())if(protocol.equals("TLSv1.3")||protocol.equals("TLSv1.2"))modern.add(protocol);if(modern.isEmpty())throw new SSLException("Modern TLS unavailable.");params.setProtocols(modern.toArray(new String[0]));tls.setSSLParameters(params);if(!"HTTPS".equals(tls.getSSLParameters().getEndpointIdentificationAlgorithm()))throw new SSLException("HTTPS endpoint verification unavailable.");
                    tls.setSoTimeout(remaining(deadline));tls.startHandshake();cancel.check();remaining(deadline);
                    // HTTPS endpoint identification runs during startHandshake with the platform trust managers.
                    String request=requestText(uri,resource);
                    tls.getOutputStream().write(request.getBytes(StandardCharsets.US_ASCII));tls.getOutputStream().flush();
                    return response(new BufferedInputStream(tls.getInputStream(),8192),deadline,cancel,resource);
                }
            }catch(SSLException e){cancel.check();throw new IOException("TLS verification or negotiation failed.",e);}catch(Refused e){throw e;}catch(IOException e){cancel.check();remaining(deadline);failure=e;}
            finally{try{raw.close();}catch(IOException ignored){}cancel.clear(raw);}
        }
        throw new IOException("Public HTTPS connection failed.",failure);
    }
    private static String requestText(URI uri,Resource resource) {
        String target=uri.getRawPath()+(uri.getRawQuery()==null?"":"?"+uri.getRawQuery());
        return "GET "+target+" HTTP/1.1\r\nHost: "+uri.getHost()+"\r\nUser-Agent: SpaceBrowser-Android/0.1\r\nAccept: "+(resource==Resource.CSS?"text/css":resource==Resource.IMAGE?"image/png, image/jpeg, image/webp":"text/html, text/plain;q=0.9")+"\r\nAccept-Encoding: "+(resource==Resource.IMAGE?"identity":"gzip, identity")+"\r\nConnection: close\r\n\r\n";
    }
    private static final class Response {
        final String redirect,type,encoding;final byte[] body;final boolean csp;
        Response(String redirect,String type,String encoding,byte[] body,boolean csp){this.redirect=redirect;this.type=type;this.encoding=encoding;this.body=body;this.csp=csp;}
    }
    private static final class Reader {
        final InputStream in;final long deadline;final Cancel cancel;final int cap;
        Reader(InputStream in,long deadline,Cancel cancel,int cap){this.in=in;this.deadline=deadline;this.cancel=cancel;this.cap=cap;}
        void check() throws IOException{cancel.check();remaining(deadline);}
        int read() throws IOException{check();return in.read();}
        String line(int max) throws IOException {ByteArrayOutputStream out=new ByteArrayOutputStream();while(out.size()<=max){int v=read();if(v<0)throw new EOFException("Truncated response.");if(v=='\r'){if(read()!='\n')throw new Refused("Invalid HTTP line.");return out.toString("ISO-8859-1");}if(v=='\n'||v==0||v<32&&v!='\t'||v==127)throw new Refused("Invalid HTTP line.");out.write(v);}throw new Refused("HTTP line limit.");}
        void bytes(ByteArrayOutputStream out,int count) throws IOException {if(count<0||count>cap-out.size())throw new Refused("Page exceeds preview size limit.");byte[] b=new byte[Math.min(8192,Math.max(1,count))];while(count>0){check();int n=in.read(b,0,Math.min(count,b.length));if(n<0)throw new EOFException("Truncated response.");if(n==0)continue;out.write(b,0,n);count-=n;}}
        byte[] untilClose() throws IOException{ByteArrayOutputStream out=new ByteArrayOutputStream();byte[] b=new byte[8192];for(;;){check();int n=in.read(b);if(n<0)return out.toByteArray();if(n>cap-out.size())throw new Refused("Page exceeds preview size limit.");out.write(b,0,n);}}
    }
    private static Map<String,String> headers(Reader r) throws IOException {Map<String,String> h=new HashMap<>();int size=0;for(int n=0;n<100;n++){String line=r.line(MAX_LINE);size+=line.length()+2;if(size>MAX_HEADERS)throw new Refused("HTTP header limit.");if(line.isEmpty())return h;int colon=line.indexOf(':');if(colon<=0||!line.substring(0,colon).matches("[!#$%&'*+.^_`|~0-9A-Za-z-]+"))throw new Refused("Malformed header.");String name=line.substring(0,colon).toLowerCase(Locale.ROOT),value=line.substring(colon+1).trim();if(name.equals("content-security-policy")||name.equals("content-security-policy-report-only")){h.put("csp-present","yes");}else if(name.equals("content-length")||name.equals("transfer-encoding")||name.equals("content-type")||name.equals("content-encoding")||name.equals("location")){if(h.put(name,value)!=null)throw new Refused("Ambiguous HTTP header.");}}throw new Refused("HTTP header count limit.");}
    private static Response response(InputStream input,long deadline,Cancel cancel,Resource resource) throws IOException {
        int cap=resource==Resource.CSS?MAX_CSS:resource==Resource.IMAGE?MAX_IMAGE:MAX_BODY;Reader r=new Reader(input,deadline,cancel,cap);int status=0;Map<String,String> h=null;
        for(int i=0;i<3;i++){String line=r.line(2048);if(!line.matches("HTTP/1\\.[01] [1-5][0-9][0-9]( .*)?"))throw new Refused("Unsupported HTTP response.");status=Integer.parseInt(line.substring(9,12));h=headers(r);if(status>=200)break;if(status==101)throw new Refused("Protocol upgrade refused.");}
        if(status==301||status==302||status==303||status==307||status==308){String redirect=h.get("location");if(redirect==null||redirect.length()>MAX_URL)throw new Refused("Invalid redirect.");return new Response(redirect,null,null,null,false);}
        if(status<200||status>=300)throw new Refused("HTTP status "+status+".");
        String type=h.get("content-type"),encoding=h.get("content-encoding"),te=h.get("transfer-encoding"),cl=h.get("content-length");
        if(type==null||encoding!=null&&!encoding.equalsIgnoreCase("identity")&&(resource==Resource.IMAGE||!encoding.equalsIgnoreCase("gzip")))throw new Refused("Unsupported response encoding or type.");
        String mime=type.split(";",2)[0].trim().toLowerCase(Locale.ROOT);if(resource==Resource.CSS?!mime.equals("text/css"):resource==Resource.IMAGE?!mime.equals("image/png")&&!mime.equals("image/jpeg")&&!mime.equals("image/webp"):!mime.equals("text/html")&&!mime.equals("text/plain")&&!mime.equals("application/xhtml+xml"))throw new Refused("Unsupported response MIME.");
        ByteArrayOutputStream out=new ByteArrayOutputStream();
        if(te!=null){if(!te.equalsIgnoreCase("chunked")||cl!=null)throw new Refused("Ambiguous HTTP body framing.");int chunks=0;for(;;){if(++chunks>16384)throw new Refused("HTTP chunk limit.");String length=r.line(1024).split(";",2)[0];if(!length.matches("[0-9a-fA-F]{1,8}"))throw new Refused("Invalid HTTP chunk.");long n=Long.parseLong(length,16);if(n==0){headers(r);break;}if(n>cap-out.size())throw new Refused("Page exceeds preview size limit.");r.bytes(out,(int)n);if(r.read()!='\r'||r.read()!='\n')throw new Refused("Invalid HTTP chunk ending.");}}
        else if(cl!=null){if(!cl.matches("[0-9]{1,8}"))throw new Refused("Invalid body length.");long n=Long.parseLong(cl);if(n>cap)throw new Refused("Page exceeds preview size limit.");r.bytes(out,(int)n);}
        else return new Response(null,type,encoding,r.untilClose(),h.containsKey("csp-present"));
        return new Response(null,type,encoding,out.toByteArray(),h.containsKey("csp-present"));
    }
    private static Document decode(URI uri,Response r) throws IOException {return new Document(uri,decodeText(r,MAX_BODY),r.type.split(";",2)[0].trim().equalsIgnoreCase("text/plain"),r.csp);}
    private static byte[] decodeText(Response r,int cap) throws IOException {
        if(r.redirect!=null||r.type==null||r.body==null)throw new Refused("Missing response content.");
        String[] parts=r.type.split(";");
        Charset cs=StandardCharsets.UTF_8;boolean found=false;for(int i=1;i<parts.length;i++){String[] p=parts[i].trim().split("=",2);if(p.length==2&&p[0].trim().equalsIgnoreCase("charset")){if(found)throw new Refused("Ambiguous charset.");found=true;String name=p[1].trim().replace("\"","").toLowerCase(Locale.ROOT);if(name.equals("utf-8")||name.equals("utf8"))cs=StandardCharsets.UTF_8;else if(name.equals("us-ascii"))cs=StandardCharsets.US_ASCII;else if(name.equals("iso-8859-1")||name.equals("windows-1252"))cs=Charset.forName("windows-1252");else throw new Refused("Unsupported page charset.");}}
        byte[] body=r.body;if("gzip".equalsIgnoreCase(r.encoding)){try(java.util.zip.GZIPInputStream gz=new java.util.zip.GZIPInputStream(new ByteArrayInputStream(body))){ByteArrayOutputStream decoded=new ByteArrayOutputStream();byte[] buffer=new byte[8192];for(int n;(n=gz.read(buffer))!=-1;){if(n>cap-decoded.size())throw new Refused("Decoded page exceeds preview size limit.");decoded.write(buffer,0,n);}body=decoded.toByteArray();}}
        try{String text=cs.newDecoder().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(body)).toString();if(text.startsWith("\ufeff"))text=text.substring(1);byte[] bytes=text.getBytes(StandardCharsets.UTF_8);if(bytes.length==0||bytes.length>cap)throw new Refused("Empty or oversized page.");return bytes;}catch(CharacterCodingException e){throw new Refused("Page text is not valid supported encoding.");}
    }
    // Pure parser entry point for deterministic bounded HTTP fixtures; no connection.
    static Document testResponse(URI uri,byte[] wire) throws IOException {return decode(uri,response(new ByteArrayInputStream(wire),System.nanoTime()+TimeUnit.SECONDS.toNanos(5),new Cancel(),Resource.PAGE));}
    static byte[] testCssResponse(byte[] wire) throws IOException {return decodeText(response(new ByteArrayInputStream(wire),System.nanoTime()+TimeUnit.SECONDS.toNanos(5),new Cancel(),Resource.CSS),MAX_CSS);}
    static Image testImageResponse(byte[] wire)throws IOException{return image(response(new ByteArrayInputStream(wire),System.nanoTime()+TimeUnit.SECONDS.toNanos(5),new Cancel(),Resource.IMAGE));}
    // Runs only when the existing standalone JVM test explicitly calls it.
    // Fixed inert responses exercise the real page/CSS/image redirect loops;
    // no actual DNS, socket, HTTP or tracker request can occur in this fixture.
    static void testTrackerProtection() throws IOException {
        testTrackerMatcher();
        final int[] calls={0};
        HopTransport harmless=(uri,deadline,cancel,resource)->{
            calls[0]++;
            String request=requestText(uri,resource).toLowerCase(Locale.ROOT);
            if(request.contains("\r\ncookie:")||request.contains("\r\nauthorization:")||
                    request.contains("\r\nreferer:"))throw new AssertionError("ambient ID header");
            if(resource==Resource.CSS)return new Response(null,"text/css",null,new byte[]{'x','{','}'},false);
            if(resource==Resource.IMAGE)return new Response(null,"image/png",null,new byte[]{1},false);
            return new Response(null,"text/html",null,new byte[]{'<','p','>'},false);
        };
        for(String url:new String[]{
                "https://google-analytics.com/collect?client_id=synthetic-secret",
                "https://WWW.GOOGLE-ANALYTICS.COM/pixel.png",
                "https://region1.google-analytics.com/style.css",
                "https://api.mixpanel.com/track","https://api-js.mixpanel.com/track",
                "https://api-eu.mixpanel.com/track","https://api-in.mixpanel.com/track",
                "https://api2.amplitude.com/2/httpapi","https://API2.AMPLITUDE.COM/2/httpapi",
                "https://api.eu.amplitude.com/2/httpapi",
                "https://api.segment.io/v1/track","https://events.eu1.segmentapis.com/v1/track",
                "https://browser-intake-datadoghq.com/api/v2/rum",
                "https://browser-intake-us3-datadoghq.com/api/v2/rum",
                "https://browser-intake-us5-datadoghq.com/api/v2/rum",
                "https://browser-intake-datadoghq.eu/api/v2/rum",
                "https://browser-intake-ap1-datadoghq.com/api/v2/rum",
                "https://browser-intake-ap2-datadoghq.com/api/v2/rum",
                "https://browser-intake-uk1-datadoghq.com/api/v2/rum"}){
            URI target=address(url);
            calls[0]=0;
            expectTracker(()->fetch(target,new Cancel(),harmless));
            expectTracker(()->fetchCss(target,"/style.css",cssDeadline(),new Cancel(),harmless));
            expectTracker(()->fetchImage(target,"/pixel.png",cssDeadline(),new Cancel(),harmless));
            if(calls[0]!=0)throw new AssertionError("denied resource entered DNS/TCP/HTTP transport");
        }
        for(String url:new String[]{"https://www.google-analytics.com./collect","https://api2.amplitude.com./2/httpapi"}){
            try{address(url);throw new AssertionError("trailing dot accepted");}
            catch(Refused expected){/* Existing DNS host policy remains strict. */}
        }
        URI start=address("https://example.com/start");
        for(String blocked:new String[]{"https://google-analytics.com/pixel.png?client_id=synthetic-secret",
                "https://api2.amplitude.com/2/httpapi?client_id=synthetic-secret",
                "https://browser-intake-datadoghq.eu/api/v2/rum"}){
            calls[0]=0;
            HopTransport redirecting=(uri,deadline,cancel,resource)->{
                calls[0]++;
                return new Response(uri.equals(start)?"/next":blocked,null,null,null,false);
            };
            expectTracker(()->fetch(start,new Cancel(),redirecting));
            if(calls[0]!=2)throw new AssertionError("blocked third hop entered transport");
        }
        calls[0]=0;
        HopTransport cookieRedirect=(uri,deadline,cancel,resource)->{
            if(uri.equals(start)){
                calls[0]++;
                byte[] wire="HTTP/1.1 302 Found\r\nLocation: /next\r\nSet-Cookie: id=synthetic-secret\r\nContent-Length: 0\r\n\r\n".getBytes(StandardCharsets.US_ASCII);
                return response(new ByteArrayInputStream(wire),deadline,cancel,resource);
            }
            return harmless.send(uri,deadline,cancel,resource);
        };
        fetch(start,new Cancel(),cookieRedirect);
        if(calls[0]!=2)throw new AssertionError("allowed redirect did not use two hops");
        HopTransport resourceRedirect=(uri,deadline,cancel,resource)->{
            calls[0]++;
            return new Response("https://google-analytics.com/pixel.png",null,null,null,false);
        };
        calls[0]=0;
        try{fetchCss(start,"/style.css",cssDeadline(),new Cancel(),resourceRedirect);throw new AssertionError("CSS cross-origin redirect accepted");}
        catch(Refused expected){if(!"Cross-origin stylesheet refused.".equals(expected.getMessage()))throw expected;}
        try{fetchImage(start,"/pixel.png",cssDeadline(),new Cancel(),resourceRedirect);throw new AssertionError("image cross-origin redirect accepted");}
        catch(Refused expected){if(!"Cross-origin image refused.".equals(expected.getMessage()))throw expected;}
        if(calls[0]!=2)throw new AssertionError("cross-origin resource entered next transport");
        for(String url:new String[]{"https://google-analytics.com.example.com/style.css",
                "https://notgoogle-analytics.com/logo.png","https://api.mixpanel.com.example.com/pixel.png",
                "https://analytics.google.com/analytics/web/","https://analytics.amplitude.com/",
                "https://api.amplitude.com/","https://cdn.amplitude.com/style.css",
                "https://app.datadoghq.com/","https://cdn.segment.com/image.png",
                "https://sdk-configuration.browser-intake-datadoghq.com/config",
                "https://browser-intake-datadoghq.com.example.com/pixel.png",
                "https://child.api2.amplitude.com/image.png","https://fonts.gstatic.com/font.woff2",
                "https://example.com/google-analytics.com?client_id=synthetic"}){
            calls[0]=0;URI allowed=address(url);
            fetch(allowed,new Cancel(),harmless);
            fetchCss(allowed,"/style.css",cssDeadline(),new Cancel(),harmless);
            fetchImage(allowed,"/image.png",cssDeadline(),new Cancel(),harmless);
            if(calls[0]!=3)throw new AssertionError("unlisted same-origin asset refused");
        }
    }

    private static String repeated(char c,int n){
        char[] chars=new char[n];Arrays.fill(chars,c);return new String(chars);
    }
    private static boolean referenceTracker(String host){
        if(Arrays.asList(TRACKER_EXACT).contains(host))return true;
        List<String> labels=Arrays.asList(host.split("\\."));
        for(String suffix:TRACKER_SUFFIX){
            List<String> zone=Arrays.asList(suffix.split("\\."));
            if(labels.size()>=zone.size()&&labels.subList(labels.size()-zone.size(),labels.size()).equals(zone))return true;
        }
        return false;
    }
    private static void testTrackerMatcher(){
        if(TRACKER_EXACT.length!=15||!Arrays.equals(TRACKER_SUFFIX,new String[]{"google-analytics.com"}))throw new AssertionError("tracker table count");
        for(int i=1;i<TRACKER_EXACT.length;i++)if(TRACKER_EXACT[i-1].compareTo(TRACKER_EXACT[i])>=0)throw new AssertionError("unsorted tracker table");
        String longHost=repeated('a',63)+"."+repeated('b',63)+"."+repeated('c',63)+"."+repeated('d',61);
        if(longHost.length()!=253)throw new AssertionError("long fixture size");
        List<String> corpus=new ArrayList<>(Arrays.asList(longHost,"analytics.amplitude.com",
                "fonts.gstatic.com","google-analytics.com","x.y.google-analytics.com",
                "google-analytics.com.example.com","evilgoogle-analytics.com"));
        for(String host:TRACKER_EXACT)Collections.addAll(corpus,host,"x."+host,host+".example.com");
        boolean[] expected=new boolean[corpus.size()];
        for(int i=0;i<expected.length;i++)expected[i]=referenceTracker(corpus.get(i));
        int denied=0;long start=System.nanoTime();
        for(int i=0;i<100000;i++){
            int at=i%corpus.size();boolean blocked=trackerHostBlocked(corpus.get(at));
            if(blocked!=expected[at])throw new AssertionError("tracker matcher/reference mismatch");
            if(blocked)denied++;
        }
        long elapsed=System.nanoTime()-start;int bytes=0;
        for(String host:TRACKER_EXACT)bytes+=host.length();
        for(String host:TRACKER_SUFFIX)bytes+=host.length();
        if(denied!=32692||bytes!=386)throw new AssertionError("tracker matcher bounds");
        System.out.println("synthetic tracker classifications=100000 denied="+denied+" host-string-bytes="+bytes+" elapsed-ns="+elapsed);
    }
    private interface InertCheck {void run() throws IOException;}
    private static void expectTracker(InertCheck check) throws IOException {
        try{check.run();throw new AssertionError("tracker request accepted");}
        catch(Refused expected){if(!"Tracker blocked.".equals(expected.getMessage()))throw expected;}
    }

}
