// SPDX-License-Identifier: MPL-2.0
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Runtime.Loader;
using System.Text;

namespace Cairn.Managed;

public static unsafe class Exports
{
    private const int Version=2, MaxImage=32*1024*1024;
    private static readonly object Gate=new();
    private static readonly Dictionary<ulong,Instance> Live=new();
    private static ulong Next;
    [ThreadStatic] private static string? Error;
    private sealed class ScriptContext : AssemblyLoadContext
    {
        public ScriptContext():base(isCollectible:true){}
        protected override Assembly? Load(AssemblyName name) =>
            name.Name==typeof(Behaviour).Assembly.GetName().Name ? typeof(Behaviour).Assembly : null;
    }
    private sealed record Instance(ScriptContext Context,Behaviour Script,ulong Entity);
    private static bool Valid(Frame* frame,int bytes) =>
        frame!=null && bytes==sizeof(Frame) && frame->Version==Version;
    private static int Fail(Exception ex) { Error=ex.GetBaseException().Message; return -1; }

    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int AbiVersion()=>Version;
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int LastError(byte* dest,int capacity)
    {
        if(dest==null || capacity<=0 || capacity>16384)return -1;
        try{
            var b=Encoding.UTF8.GetBytes(Error??"Managed callback failed");
            int n=Math.Min(b.Length,capacity);
            b.AsSpan(0,n).CopyTo(new Span<byte>(dest,n));
            return n;
        }catch{return -1;}
    }
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int Open(byte* image,int length,byte* typeName,int nameLength,Frame* frame,int frameSize,ulong* handle)
    {
        Error=null;
        if(handle==null || !Valid(frame,frameSize)||image==null||length<=0||length>MaxImage||typeName==null||nameLength<=0||nameLength>256)
            return Fail(new ArgumentException("Managed Open ABI or input mismatch"));
        *handle=0;
        ScriptContext? ctx=null;Behaviour? script=null;
        try{
            string name=Encoding.UTF8.GetString(new ReadOnlySpan<byte>(typeName,nameLength));
            ctx=new ScriptContext();
            // The complete image was staged by Rust. No locks remain on build output.
            using var stream=new MemoryStream(new ReadOnlySpan<byte>(image,length).ToArray(),writable:false);
            var asm=ctx.LoadFromStream(stream);
            var type=asm.GetType(name,false,false)??asm.GetTypes().SingleOrDefault(t=>t.Name==name);
            if(type==null || type.IsAbstract || !typeof(Behaviour).IsAssignableFrom(type))
                throw new InvalidOperationException($"Behaviour '{name}' not found or incompatible");
            script=(Behaviour?)Activator.CreateInstance(type)??throw new InvalidOperationException("Behaviour requires public parameterless constructor");
            script.Entity=new Entity(frame->EntityId);
            script.Start(in *frame);
            lock(Gate){
                if(Next==ulong.MaxValue)throw new InvalidOperationException("Behaviour ID limit");
                ulong id=++Next;
                Live.Add(id,new Instance(ctx,script,frame->EntityId));
                *handle=id;
            }
            return 0;
        }catch(Exception ex){
            try{script?.Destroy();}catch{}
            ctx?.Unload();
            return Fail(ex);
        }
    }
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int Tick(ulong handle,Frame* frame,int frameSize,TransformDelta* output,int outputSize)
    {
        Error=null;
        try{
            if(!Valid(frame,frameSize)||output==null||outputSize!=sizeof(TransformDelta))throw new ArgumentException("Managed Tick ABI mismatch");
            lock(Gate){
                if(!Live.TryGetValue(handle,out var script)||script.Entity!=frame->EntityId)throw new InvalidOperationException("Invalid entity/behaviour handle");
                *output=script.Script.Update(in *frame);
            }
            return 0;
        }catch(Exception ex){return Fail(ex);}
    }
    /// Connects the engine callbacks. The table is copied; its functions live as long as the engine.
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int Bind(void* api,int size)
    {
        Error=null;
        try{
            var table=(HostApi*)api;
            if(table==null||size!=sizeof(HostApi)||table->Version!=Version||table->Size!=size)
                throw new ArgumentException("Managed engine API mismatch");
            Native.Bind(in *table);
            return 0;
        }catch(Exception ex){return Fail(ex);}
    }
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int Trigger(ulong handle,int kind,ulong other)
    {
        Error=null;
        try{
            lock(Gate){
                if(!Live.TryGetValue(handle,out var script))throw new InvalidOperationException("Invalid behaviour handle");
                var entity=new Entity(other);
                switch(kind){
                    case 0:script.Script.OnTriggerEnter(entity);break;
                    case 1:script.Script.OnTriggerStay(entity);break;
                    case 2:script.Script.OnTriggerExit(entity);break;
                    default:throw new ArgumentException("Unknown trigger event");
                }
            }
            return 0;
        }catch(Exception ex){return Fail(ex);}
    }
    [UnmanagedCallersOnly(CallConvs=new[]{typeof(CallConvCdecl)})]
    public static int Close(ulong handle)
    {
        Error=null;
        Instance? old=null;
        try{
            lock(Gate){Live.Remove(handle,out old);}
            if(old==null)return 0;
            old.Script.Destroy();
            return 0;
        }catch(Exception ex){return Fail(ex);}
        finally{old?.Context.Unload();}
    }
}
