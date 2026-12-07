fn main() {
    tcc_g15_rs::toast::init();
    let result = tcc_g15_rs::toast::show("TCC G15", "测试通知：已切换到 G 模式");
    println!("{result:?}");
    std::thread::sleep(std::time::Duration::from_secs(2));
}
